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
    fmt,
    rc::Rc,
    sync::Arc,
};

use sui_reactive::{Observable, Signal};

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
    /// A `Source<T>` for the `T` of `type_id`.
    source: Rc<dyn Any>,
}

/// Where a provided value of type `T` is read from.
struct Source<T>(Arc<dyn Observable<T>>);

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
    pub fn with_source<T, O>(mut self, source: O) -> Self
    where
        T: 'static,
        O: Observable<T> + 'static,
    {
        let type_id = TypeId::of::<T>();
        let entries = Rc::make_mut(&mut self.entries);
        entries.retain(|entry| entry.type_id != type_id);
        entries.push(Entry {
            type_id,
            source: Rc::new(Source::<T>(Arc::new(source))),
        });
        self
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether `self` and `other` are handles to the same set.
    pub fn same_as(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.entries, &other.entries)
    }

    fn source<T: 'static>(&self) -> Option<&Arc<dyn Observable<T>>> {
        let type_id = TypeId::of::<T>();
        self.entries
            .iter()
            .find(|entry| entry.type_id == type_id)
            .and_then(|entry| entry.source.downcast_ref::<Source<T>>())
            .map(|source| &source.0)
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
            values,
        }))
    }

    fn source<T: 'static>(&self) -> Option<&Arc<dyn Observable<T>>> {
        let mut scope = Some(self);
        while let Some(current) = scope {
            if let Some(source) = current.values.source::<T>() {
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
    scope.and_then(|scope| scope.source::<T>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read<T: 'static>(scope: Option<&Rc<InheritedScope>>) -> Option<T> {
        source::<T>(scope).map(|source| source.get())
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
}
