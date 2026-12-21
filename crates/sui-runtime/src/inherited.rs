//! Values a widget provides to the widgets under it.
//!
//! A widget names what it provides with [`Widget::provides`]. Every widget
//! under it, however deep, reads the nearest value of a type from its
//! context, as with [`MeasureCtx::inherited`]. A read during measure,
//! arrange, paint or semantics also follows the value: when it changes, the
//! runtime runs that pass again for the widgets that read it, and for no
//! others.
//!
//! [`Widget::provides`]: crate::Widget::provides
//! [`MeasureCtx::inherited`]: crate::MeasureCtx::inherited

use std::{
    any::{Any, TypeId},
    cell::RefCell,
    fmt,
    rc::Rc,
    sync::Arc,
};

use sui_reactive::{Observable, Observer, Signal, SourceId, Subscription};

/// The values a widget, or a window, provides to what is under it.
///
/// A value is found by its type, so a set holds one value of a type. Give a
/// value a type of its own to keep it apart from others: a `struct
/// EditorTokens { .. }`, not a bare `f32`.
///
/// Cloning is cheap and gives a handle to the same set. A widget keeps the
/// set it was built with and returns a clone from [`Widget::provides`]; the
/// runtime tells one set from another by identity, so a widget that returned
/// a new set on every call would have its subtree measured again each time.
///
/// [`Widget::provides`]: crate::Widget::provides
#[derive(Clone, Default)]
pub struct InheritedValues {
    entries: Rc<Vec<Entry>>,
}

#[derive(Clone)]
struct Entry {
    type_id: TypeId,
    provided: Provided,
}

/// How a set comes by its value of one type.
#[derive(Clone)]
enum Provided {
    /// A `Source<T>` for the `T` of the entry.
    Source(Rc<dyn Any>),
    /// Makes the `Source<T>` of the entry for a widget that stands in the
    /// scope it is given, from the value of type `T` that scope holds.
    Derived(Rc<DeriveSource>),
}

type DeriveSource = dyn Fn(Option<&Rc<InheritedScope>>) -> Rc<dyn Any>;

/// Makes a value of type `T` from the one provided above, if there is one.
type Make<T> = dyn Fn(Option<&T>) -> T;

/// Where a provided value of type `T` is read from.
struct Source<T> {
    observable: Arc<dyn Observable<T>>,
    snapshot: RefCell<Option<(u64, Rc<T>)>>,
}

impl<T> Source<T> {
    fn new(observable: Arc<dyn Observable<T>>) -> Self {
        Self {
            observable,
            snapshot: RefCell::new(None),
        }
    }

    // A source is shared by all descendants. Keep at most one copy of a
    // versioned value even when hundreds of widgets use it in several passes.
    fn snapshot(&self) -> Rc<T> {
        let version = self.observable.value_version();
        if let Some(version) = version
            && let Some((cached, value)) = self.snapshot.borrow().as_ref()
            && *cached == version
        {
            return Rc::clone(value);
        }
        let value = Rc::new(self.observable.get());
        if let Some(version) = version {
            *self.snapshot.borrow_mut() = Some((version, value.clone()));
        }
        value
    }
}

/// A value made from the value of the same type provided above it.
struct Derived<T> {
    id: SourceId,
    above: Option<Arc<dyn Observable<T>>>,
    make: Rc<Make<T>>,
    /// The value made last, with the version of the value above it was made
    /// from.
    made: RefCell<Option<(u64, T)>>,
}

impl<T> Derived<T> {
    /// The version of the value above. A value with nothing above it is
    /// made from nothing, which never changes.
    fn version_above(&self) -> Option<u64> {
        match &self.above {
            Some(above) => above.value_version(),
            None => Some(0),
        }
    }
}

impl<T: Clone> Observable<T> for Derived<T> {
    fn source_id(&self) -> SourceId {
        self.id
    }

    fn source_name(&self) -> Arc<str> {
        match &self.above {
            Some(above) => above.source_name(),
            None => Arc::from("Derived"),
        }
    }

    fn get(&self) -> T {
        // Read the version first: the value read after it is at least as new.
        let version = self.version_above();
        if let Some(version) = version
            && let Some((made_from, value)) = &*self.made.borrow()
            && *made_from == version
        {
            return value.clone();
        }
        // `make` is the caller's code: nothing is borrowed or locked while
        // it runs.
        let above = self.above.as_ref().map(|above| above.get());
        let value = (self.make)(above.as_ref());
        if let Some(version) = version {
            *self.made.borrow_mut() = Some((version, value.clone()));
        }
        value
    }

    fn value_version(&self) -> Option<u64> {
        self.version_above()
    }

    /// The value changes when the value above does, and only then.
    fn subscribe(&self, observer: Observer) -> Subscription {
        match &self.above {
            Some(above) => above.subscribe(observer),
            None => Subscription::new(observer),
        }
    }
}

/// A source behind the handle the runtime reads it through.
fn shared<T, O>(source: O) -> Arc<dyn Observable<T>>
where
    T: 'static,
    O: Observable<T> + 'static,
{
    Arc::new(source)
}

impl InheritedValues {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a value that stays as it is. A value of the same type that the
    /// set already holds is replaced.
    pub fn with<T>(self, value: T) -> Self
    where
        T: Clone + 'static,
    {
        self.with_source(Signal::new(value))
    }

    /// Adds a value that follows `source`, such as a `Signal<T>`: the widgets
    /// that read the value are measured or painted again when it changes. A
    /// value of the same type that the set already holds is replaced.
    pub fn with_source<T, O>(self, source: O) -> Self
    where
        T: 'static,
        O: Observable<T> + 'static,
    {
        self.provide::<T>(Provided::Source(Rc::new(Source::<T>::new(shared(source)))))
    }

    /// Adds a value made from the value of the same type provided above the
    /// widget that provides this set: by a widget further up, or by the
    /// window. `make` gets `None` where nothing above provides one. A value
    /// of the same type that the set already holds is replaced.
    ///
    /// The value follows the one above it: when that changes, the widgets
    /// that read this value are measured or painted again. `make` is called
    /// again then and not before, so its result should depend on the value
    /// above alone.
    ///
    /// ```ignore
    /// #[derive(Clone, Default)]
    /// struct EditorTokens {
    ///     gutter_width: f32,
    /// }
    ///
    /// // The tokens of the editor around a minimap, with a narrower gutter.
    /// let minimap = InheritedValues::new().with_derived(|above: Option<&EditorTokens>| {
    ///     let mut tokens = above.cloned().unwrap_or_default();
    ///     tokens.gutter_width *= 0.5;
    ///     tokens
    /// });
    /// ```
    pub fn with_derived<T>(self, make: impl Fn(Option<&T>) -> T + 'static) -> Self
    where
        T: Clone + 'static,
    {
        let make: Rc<Make<T>> = Rc::new(make);
        self.provide::<T>(Provided::Derived(Rc::new(move |above| {
            Rc::new(Source::<T>::new(shared(Derived {
                id: SourceId::new(),
                above: source::<T>(above).cloned(),
                make: Rc::clone(&make),
                made: RefCell::new(None),
            })))
        })))
    }

    fn provide<T: 'static>(mut self, provided: Provided) -> Self {
        let type_id = TypeId::of::<T>();
        let entries = Rc::make_mut(&mut self.entries);
        entries.retain(|entry| entry.type_id != type_id);
        entries.push(Entry { type_id, provided });
        self
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether `self` and `other` are handles to the same set.
    pub fn same_as(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.entries, &other.entries)
    }

    /// The sources of the set's values for a widget that provides the set
    /// under the scope `above`.
    fn sources(&self, above: Option<&Rc<InheritedScope>>) -> Vec<(TypeId, Rc<dyn Any>)> {
        self.entries
            .iter()
            .map(|entry| {
                let source = match &entry.provided {
                    Provided::Source(source) => Rc::clone(source),
                    Provided::Derived(derive) => derive(above),
                };
                (entry.type_id, source)
            })
            .collect()
    }
}

impl fmt::Debug for InheritedValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InheritedValues")
            .field("len", &self.entries.len())
            .finish()
    }
}

/// What one widget sees: the values it provides itself, over those of the
/// scope it stands in.
pub(crate) struct InheritedScope {
    parent: Option<Rc<InheritedScope>>,
    values: InheritedValues,
    /// A `Source<T>` for each type `T` of `values`. A value made from the
    /// one above it reads the scope this one stands in.
    sources: Vec<(TypeId, Rc<dyn Any>)>,
}

impl fmt::Debug for InheritedScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InheritedScope")
            .field("values", &self.values)
            .field("has_parent", &self.parent.is_some())
            .finish()
    }
}

impl InheritedScope {
    /// The scope of a widget that provides `values` and stands in `parent`.
    /// `current` is the scope the widget had before, kept where it still
    /// says the same, so that the widgets under it see no change.
    pub(crate) fn resolve(
        current: Option<&Rc<InheritedScope>>,
        parent: Option<&Rc<InheritedScope>>,
        values: Option<InheritedValues>,
    ) -> Option<Rc<InheritedScope>> {
        let Some(values) = values.filter(|values| !values.is_empty()) else {
            return parent.cloned();
        };
        if let Some(current) = current
            && same_scope(current.parent.as_ref(), parent)
            && current.values.same_as(&values)
        {
            return Some(Rc::clone(current));
        }
        Some(Rc::new(InheritedScope {
            parent: parent.cloned(),
            sources: values.sources(parent),
            values,
        }))
    }

    fn source<T: 'static>(&self) -> Option<&Source<T>> {
        let type_id = TypeId::of::<T>();
        let mut scope = Some(self);
        while let Some(current) = scope {
            if let Some(source) = current
                .sources
                .iter()
                .find(|(provided, _)| *provided == type_id)
                .and_then(|(_, source)| source.downcast_ref::<Source<T>>())
            {
                return Some(source);
            }
            scope = current.parent.as_deref();
        }
        None
    }
}

/// Whether two scopes are one and the same.
pub(crate) fn same_scope(
    left: Option<&Rc<InheritedScope>>,
    right: Option<&Rc<InheritedScope>>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Rc::ptr_eq(left, right),
        _ => false,
    }
}

/// Where the nearest value of type `T` in `scope` is read from.
pub(crate) fn source<T: 'static>(
    scope: Option<&Rc<InheritedScope>>,
) -> Option<&Arc<dyn Observable<T>>> {
    scope
        .and_then(|scope| scope.source::<T>())
        .map(|entry| &entry.observable)
}

pub(crate) fn snapshot<T: 'static>(
    scope: Option<&Rc<InheritedScope>>,
    track: impl FnOnce(&dyn Observable<T>),
) -> Option<Rc<T>> {
    let entry = scope?.source::<T>()?;
    track(entry.observable.as_ref());
    Some(entry.snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read<T: 'static>(scope: Option<&Rc<InheritedScope>>) -> Option<T> {
        source::<T>(scope).map(|source| source.get())
    }

    #[test]
    fn snapshots_share_one_value_per_revision_and_scope() {
        let value = Signal::new(String::from("light"));
        let scope = InheritedScope::resolve(
            None,
            None,
            Some(InheritedValues::new().with_source(value.clone())),
        );
        let current = || snapshot::<String>(scope.as_ref(), |_| {}).unwrap();
        let first = current();
        assert!(Rc::ptr_eq(&first, &current()));
        value.set("dark".to_string());
        let changed = current();
        assert_eq!(&*first, "light");
        assert_eq!(&*changed, "dark");
        assert!(Rc::ptr_eq(&changed, &current()));
        assert!(!Rc::ptr_eq(&first, &changed));
    }

    #[test]
    fn a_set_holds_one_value_of_a_type() {
        let values = InheritedValues::new().with(1_u32).with("text").with(2_u32);
        let scope = InheritedScope::resolve(None, None, Some(values));
        assert_eq!(read::<u32>(scope.as_ref()), Some(2));
        assert_eq!(read::<&str>(scope.as_ref()), Some("text"));
        assert_eq!(read::<f32>(scope.as_ref()), None);
    }

    #[test]
    fn a_value_follows_its_source() {
        let size = Signal::new(12_u32);
        let values = InheritedValues::new().with_source(size.clone());
        let scope = InheritedScope::resolve(None, None, Some(values));
        size.set(14);
        assert_eq!(read::<u32>(scope.as_ref()), Some(14));
    }

    #[test]
    fn a_scope_stays_the_same_while_it_says_the_same() {
        let outer = InheritedScope::resolve(None, None, Some(InheritedValues::new().with(1_u32)));
        let values = InheritedValues::new().with("inner");
        let scope = InheritedScope::resolve(None, outer.as_ref(), Some(values.clone()));

        // A clone of the set is the same set, so the scope is kept.
        let again = InheritedScope::resolve(scope.as_ref(), outer.as_ref(), Some(values.clone()));
        assert!(same_scope(scope.as_ref(), again.as_ref()));

        // Another set, or another parent, makes another scope.
        let other_values = InheritedScope::resolve(
            scope.as_ref(),
            outer.as_ref(),
            Some(InheritedValues::new().with("inner")),
        );
        assert!(!same_scope(scope.as_ref(), other_values.as_ref()));
        let other_parent = InheritedScope::resolve(scope.as_ref(), None, Some(values));
        assert!(!same_scope(scope.as_ref(), other_parent.as_ref()));

        // A widget that provides nothing stands in its parent's scope.
        let plain = InheritedScope::resolve(None, outer.as_ref(), None);
        assert!(same_scope(plain.as_ref(), outer.as_ref()));
        let empty = InheritedScope::resolve(None, outer.as_ref(), Some(InheritedValues::new()));
        assert!(same_scope(empty.as_ref(), outer.as_ref()));
    }

    fn doubled() -> InheritedValues {
        InheritedValues::new()
            .with_derived(|above: Option<&u32>| above.map_or(1, |above| above * 2))
    }

    #[test]
    fn a_derived_value_is_made_from_the_value_above_it() {
        // Nothing above: the function is given none.
        let alone = InheritedScope::resolve(None, None, Some(doubled()));
        assert_eq!(read::<u32>(alone.as_ref()), Some(1));

        // The value above is the nearest one, past scopes that hold other
        // types, and a derived value above is itself derived from.
        let outer = InheritedScope::resolve(None, None, Some(InheritedValues::new().with(5_u32)));
        let between =
            InheritedScope::resolve(None, outer.as_ref(), Some(InheritedValues::new().with("x")));
        let once = InheritedScope::resolve(None, between.as_ref(), Some(doubled()));
        let twice = InheritedScope::resolve(None, once.as_ref(), Some(doubled()));
        assert_eq!(read::<u32>(once.as_ref()), Some(10));
        assert_eq!(read::<u32>(twice.as_ref()), Some(20));
        assert_eq!(read::<&str>(twice.as_ref()), Some("x"));
        // The scopes above are as they were.
        assert_eq!(read::<u32>(between.as_ref()), Some(5));

        // One set under two scopes derives from each.
        let values = doubled();
        let other = InheritedScope::resolve(None, None, Some(InheritedValues::new().with(7_u32)));
        let under_outer = InheritedScope::resolve(None, outer.as_ref(), Some(values.clone()));
        let under_other = InheritedScope::resolve(None, other.as_ref(), Some(values));
        assert_eq!(read::<u32>(under_outer.as_ref()), Some(10));
        assert_eq!(read::<u32>(under_other.as_ref()), Some(14));

        // A value set after it in the same set replaces it, and it replaces
        // one set before it.
        let replaced = InheritedScope::resolve(None, outer.as_ref(), Some(doubled().with(3_u32)));
        assert_eq!(read::<u32>(replaced.as_ref()), Some(3));
        let replaces = InheritedScope::resolve(
            None,
            outer.as_ref(),
            Some(
                InheritedValues::new()
                    .with(3_u32)
                    .with_derived(|above: Option<&u32>| above.map_or(0, |above| above + 1)),
            ),
        );
        assert_eq!(read::<u32>(replaces.as_ref()), Some(6));
    }

    #[test]
    fn a_derived_value_follows_the_value_above_it() {
        use std::{
            cell::Cell,
            sync::atomic::{AtomicUsize, Ordering},
        };

        let size = Signal::new(12_u32);
        let made = Rc::new(Cell::new(0_usize));
        let calls = Rc::clone(&made);
        let outer = InheritedScope::resolve(
            None,
            None,
            Some(InheritedValues::new().with_source(size.clone())),
        );
        let scope = InheritedScope::resolve(
            None,
            outer.as_ref(),
            Some(
                InheritedValues::new().with_derived(move |above: Option<&u32>| {
                    calls.set(calls.get() + 1);
                    above.map_or(0, |above| above + 1)
                }),
            ),
        );
        let derived = source::<u32>(scope.as_ref()).unwrap();

        // It is a source of its own, made once for each value above it.
        assert_ne!(derived.source_id(), size.source_id());
        assert_eq!(derived.get(), 13);
        assert_eq!(derived.get(), 13);
        assert_eq!(made.get(), 1);

        // A change above reaches what follows the derived value.
        let changes = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&changes);
        let subscription = derived.subscribe(Observer::new(move |_| {
            seen.fetch_add(1, Ordering::Relaxed);
        }));
        size.set(20);
        assert_eq!(changes.load(Ordering::Relaxed), 1);
        assert_eq!(derived.get(), 21);
        assert_eq!(made.get(), 2);
        drop(subscription);
        size.set(30);
        assert_eq!(changes.load(Ordering::Relaxed), 1);
        assert_eq!(derived.get(), 31);
    }
}
