use std::{
    cell::{Cell, RefCell},
    sync::{
        Arc, Mutex, MutexGuard, RwLock, Weak,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    },
};

use rustc_hash::{FxBuildHasher, FxHashMap};
use sui_core::{InvalidationKind, InvalidationRequest, InvalidationTarget, WidgetId, WindowId};
use sui_reactive::{Change, Observable, Observer, SourceId, Subscription};

use crate::ReactiveInvalidationSample;

type ExternalWaker = dyn Fn() + Send + Sync + 'static;

struct PendingReactiveInvalidation {
    request: InvalidationRequest,
    sample: ReactiveInvalidationSample,
    local_output: bool,
}

pub(crate) struct ReactiveInvalidationHub {
    pending: Mutex<Vec<PendingReactiveInvalidation>>,
    wake_pending: AtomicBool,
    waker: RwLock<Option<Arc<ExternalWaker>>>,
}

impl ReactiveInvalidationHub {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(Vec::new()),
            wake_pending: AtomicBool::new(false),
            waker: RwLock::new(None),
        })
    }

    pub(crate) fn set_waker(&self, waker: Option<Arc<ExternalWaker>>) {
        *self
            .waker
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = waker;
    }

    fn enqueue(
        &self,
        widget_id: WidgetId,
        kind: InvalidationKind,
        change: Change,
        local_output: bool,
    ) {
        let should_wake = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let sample = ReactiveInvalidationSample {
                widget_id,
                source_id: change.source_id,
                source_name: change.source_name.to_string(),
                version: change.version,
                kind,
                delivered: true,
            };
            if let Some(existing) = pending.iter_mut().find(|pending| {
                pending.sample.widget_id == widget_id
                    && pending.sample.source_id == change.source_id
                    && pending.sample.kind == kind
            }) {
                // Racing writers may deliver versions out of order; report
                // the newest one.
                if sample.version >= existing.sample.version {
                    existing.sample = sample;
                }
                existing.local_output &= local_output;
            } else {
                pending.push(PendingReactiveInvalidation {
                    request: InvalidationRequest::new(InvalidationTarget::Widget(widget_id), kind),
                    sample,
                    local_output,
                });
            }
            !self.wake_pending.swap(true, Ordering::AcqRel)
        };

        if should_wake
            && let Some(waker) = self
                .waker
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        {
            waker();
        }
    }

    pub(crate) fn drain(&self) -> Vec<(InvalidationRequest, ReactiveInvalidationSample, bool)> {
        let pending = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let pending = std::mem::take(&mut *pending);
            self.wake_pending.store(false, Ordering::Release);
            pending
        };
        pending
            .into_iter()
            .map(|pending| (pending.request, pending.sample, pending.local_output))
            .collect()
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }
}

static WINDOW_HUBS: RwLock<FxHashMap<WindowId, Weak<ReactiveInvalidationHub>>> =
    RwLock::new(FxHashMap::with_hasher(FxBuildHasher));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WidgetSubscriptionKey {
    window_id: WindowId,
    source_id: SourceId,
    kind: InvalidationKind,
    // A source may also be observed by the same widget for an ordinary
    // measure. Keep both contracts so the broader request always wins.
    structure_only: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum ObservationPhase {
    Measure,
    IntrinsicHorizontal,
    IntrinsicVertical,
    Arrange,
    Paint,
    Semantics,
    MeasureProbe,
}

impl ObservationPhase {
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

const PROBE_PHASES: u8 = ObservationPhase::MeasureProbe.bit()
    | ObservationPhase::IntrinsicHorizontal.bit()
    | ObservationPhase::IntrinsicVertical.bit();

// Event/command observers are explicit registrations rather than dependencies
// of a replayable frame phase. Keep them until the widget is dropped.
const EXPLICIT_OBSERVATION: u8 = 1 << 7;

struct WidgetSubscription {
    _subscription: Subscription,
    phases: SubscriptionPhases,
}

// Only paint and semantics callbacks need to decide at notification time
// whether an invalidation is local. All other phase masks stay under the
// registry lock and need neither shared ownership nor atomic updates.
enum SubscriptionPhases {
    Inline(u8),
    Shared(Arc<AtomicU8>),
}

impl SubscriptionPhases {
    fn add(&mut self, phase: u8) {
        match self {
            Self::Inline(mask) => *mask |= phase,
            Self::Shared(mask) => {
                mask.fetch_or(phase, Ordering::Relaxed);
            }
        }
    }

    fn clear_and_is_empty(&mut self, phases: u8) -> bool {
        match self {
            Self::Inline(mask) => {
                *mask &= !phases;
                *mask == 0
            }
            Self::Shared(mask) => mask.fetch_and(!phases, Ordering::Relaxed) & !phases == 0,
        }
    }
}

// Most phases read one source. Avoid a fresh allocation every time a
// retained widget repeats that read.
#[derive(Default)]
struct PhaseReads {
    first: Option<WidgetSubscriptionKey>,
    rest: Vec<WidgetSubscriptionKey>,
}

impl PhaseReads {
    fn contains(&self, key: &WidgetSubscriptionKey) -> bool {
        self.first.as_ref() == Some(key) || self.rest.contains(key)
    }

    fn record(&mut self, key: WidgetSubscriptionKey) {
        if self.first.is_none() {
            self.first = Some(key);
        } else if !self.contains(&key) {
            self.rest.push(key);
        }
    }
}

struct ObservationFrame {
    window_id: WindowId,
    widget_id: WidgetId,
    phase: u8,
    observed: bool,
    untracked: bool,
    // Only a rerun of a committed phase needs a list of reads to reconcile.
    reads: Option<PhaseReads>,
}

thread_local! {
    static OBSERVATIONS: RefCell<Vec<ObservationFrame>> = const { RefCell::new(Vec::new()) };
}

/// Mark the current paint or semantics result as depending on an untracked
/// input. A property reader can call this when it has no observable source.
/// The runtime then keeps this result and enclosing fragments out of the
/// output cache. This does not schedule an update or require offscreen paint.
pub fn mark_output_untracked() {
    OBSERVATIONS.with_borrow_mut(|frames| {
        if let Some(frame) = frames.last_mut() {
            frame.untracked = true;
        }
    });
}

/// Reconcile only a phase that actually executed. Cached measure/arrange and
/// retained paint paths never start a scope, so their dependencies stay live.
pub(crate) struct ObservationScope<'a> {
    observed_phases: &'a Cell<u8>,
}

impl<'a> ObservationScope<'a> {
    pub(crate) fn new(
        window_id: WindowId,
        widget_id: WidgetId,
        phase: ObservationPhase,
        observed_phases: &'a Cell<u8>,
    ) -> Self {
        OBSERVATIONS.with(|frames| {
            frames.borrow_mut().push(ObservationFrame {
                window_id,
                widget_id,
                phase: phase.bit(),
                observed: false,
                untracked: false,
                reads: (observed_phases.get() & phase.bit() != 0
                    && phase.bit() & PROBE_PHASES == 0)
                    .then(PhaseReads::default),
            })
        });
        Self { observed_phases }
    }

    pub(crate) fn output_reusable(&self) -> bool {
        OBSERVATIONS.with_borrow(|frames| !frames.last().expect("observation scope").untracked)
    }
}

impl Drop for ObservationScope<'_> {
    fn drop(&mut self) {
        let frame =
            OBSERVATIONS.with(|frames| frames.borrow_mut().pop().expect("observation scope"));
        let previous = self.observed_phases.get();
        if frame.observed {
            self.observed_phases.set(previous | frame.phase);
        }
        // A parent's cached natural size can depend on any of the constraints
        // its descendants probed. Keep their dependencies until measurement
        // invalidation also discards the affected ancestor caches.
        let Some(reads) = frame.reads else {
            return;
        };
        if std::thread::panicking() {
            return;
        }
        if !frame.observed {
            self.observed_phases.set(previous & !frame.phase);
        }
        remove_subscriptions(frame.widget_id, |key, subscription| {
            key.window_id == frame.window_id
                && !reads.contains(key)
                && subscription.phases.clear_and_is_empty(frame.phase)
        });
    }
}

fn record_observation(key: WidgetSubscriptionKey, widget_id: WidgetId) -> u8 {
    OBSERVATIONS.with(|frames| {
        let mut frames = frames.borrow_mut();
        let Some(frame) = frames
            .iter_mut()
            .rev()
            .find(|frame| frame.window_id == key.window_id && frame.widget_id == widget_id)
        else {
            return EXPLICIT_OBSERVATION;
        };
        frame.observed = true;
        if let Some(reads) = &mut frame.reads {
            reads.record(key);
        }
        frame.phase
    })
}

// Keep the first subscription in the widget's registry entry. A label
// observing a single signal never allocates a second hash table.
#[derive(Default)]
struct Subscriptions {
    first: Option<(WidgetSubscriptionKey, WidgetSubscription)>,
    rest: FxHashMap<WidgetSubscriptionKey, WidgetSubscription>,
}

impl Subscriptions {
    fn get_mut(&mut self, key: &WidgetSubscriptionKey) -> Option<&mut WidgetSubscription> {
        if let Some((first, subscription)) = &mut self.first
            && first == key
        {
            return Some(subscription);
        }
        self.rest.get_mut(key)
    }

    fn insert(&mut self, key: WidgetSubscriptionKey, subscription: WidgetSubscription) {
        if self.first.is_none() {
            self.first = Some((key, subscription));
        } else {
            self.rest.insert(key, subscription);
        }
    }

    fn extract(
        &mut self,
        mut remove: impl FnMut(&WidgetSubscriptionKey, &mut WidgetSubscription) -> bool,
    ) -> Vec<WidgetSubscription> {
        let mut removed = Vec::new();
        if self
            .first
            .as_mut()
            .is_some_and(|(key, value)| remove(key, value))
        {
            removed.push(self.first.take().unwrap().1);
        }
        removed.extend(
            self.rest
                .extract_if(|key, value| remove(key, value))
                .map(|(_, value)| value),
        );
        removed
    }

    fn len(&self) -> usize {
        usize::from(self.first.is_some()) + self.rest.len()
    }
}

// An empty bucket lets a new or unsubscribed widget skip the registry lock
// on first read and drop. Phase bits alone cannot prove this: event and
// command observers can subscribe outside an ObservationScope. Cap the
// index at 32 KiB on 64-bit hosts. Collisions only cost an extra lookup.
const SUBSCRIPTION_BUCKETS: usize = 4096;
static OCCUPANCY: [AtomicUsize; SUBSCRIPTION_BUCKETS] =
    [const { AtomicUsize::new(0) }; SUBSCRIPTION_BUCKETS];

fn occupancy(widget: WidgetId) -> &'static AtomicUsize {
    &OCCUPANCY[widget.get() as usize % SUBSCRIPTION_BUCKETS]
}

struct WidgetSubscriptions {
    by_widget: FxHashMap<WidgetId, Subscriptions>,
}

impl WidgetSubscriptions {
    // One count per widget, regardless of source count. The registry mutex
    // serializes writers; only the empty-bucket check runs outside it.
    fn for_widget(&mut self, widget: WidgetId) -> &mut Subscriptions {
        self.by_widget.entry(widget).or_insert_with(|| {
            let count = occupancy(widget);
            count.store(count.load(Ordering::Relaxed) + 1, Ordering::Release);
            Subscriptions::default()
        })
    }

    fn remove(&mut self, widget: WidgetId) -> Option<Subscriptions> {
        let removed = self.by_widget.remove(&widget)?;
        let count = occupancy(widget);
        count.store(count.load(Ordering::Relaxed) - 1, Ordering::Release);
        Some(removed)
    }
}

fn lock_subscriptions() -> MutexGuard<'static, WidgetSubscriptions> {
    static REGISTRY: Mutex<WidgetSubscriptions> = Mutex::new(WidgetSubscriptions {
        by_widget: FxHashMap::with_hasher(FxBuildHasher),
    });
    REGISTRY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn remove_subscriptions(
    widget: WidgetId,
    remove: impl FnMut(&WidgetSubscriptionKey, &mut WidgetSubscription) -> bool,
) {
    let removed = {
        let mut all = lock_subscriptions();
        let Some(subscriptions) = all.by_widget.get_mut(&widget) else {
            return;
        };
        let removed = subscriptions.extract(remove);
        if subscriptions.len() == 0 {
            all.remove(widget);
        }
        removed
    };
    // A custom observable's release hook may call back into the registry.
    drop(removed);
}

fn is_local_output_observation(kind: InvalidationKind, phases: u8) -> bool {
    let phase = match kind {
        InvalidationKind::Paint => ObservationPhase::Paint,
        InvalidationKind::Semantics => ObservationPhase::Semantics,
        _ => return false,
    };
    // Explicit event/command observers and reads from any other phase keep the
    // original subtree invalidation contract. Read the current phase membership:
    // cached phases retain subscriptions, and conditional reads can change it.
    phases == phase.bit()
}

pub(crate) fn register_window(window_id: WindowId, hub: &Arc<ReactiveInvalidationHub>) {
    WINDOW_HUBS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(window_id, Arc::downgrade(hub));
}

pub(crate) fn unregister_window(window_id: WindowId) {
    WINDOW_HUBS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&window_id);
}

pub(crate) fn clear_widget(widget_id: WidgetId) {
    if occupancy(widget_id).load(Ordering::Acquire) == 0 {
        return;
    }
    let removed = lock_subscriptions().remove(widget_id);
    drop(removed);
}

/// Drop conservative probe dependencies when the corresponding layout caches
/// are invalidated. Ordinary committed phases retain their own subscriptions.
pub(crate) fn clear_probe_observations(widget_id: WidgetId, observed: &Cell<u8>) {
    let phases = PROBE_PHASES;
    if observed.get() & phases == 0 {
        return;
    }
    observed.set(observed.get() & !phases);
    remove_subscriptions(widget_id, |_, subscription| {
        subscription.phases.clear_and_is_empty(phases)
    });
}

#[cfg(test)]
pub(crate) fn subscription_count(widget_id: WidgetId) -> usize {
    lock_subscriptions()
        .by_widget
        .get(&widget_id)
        .map_or(0, Subscriptions::len)
}

pub(crate) fn observe<T, O>(
    window_id: WindowId,
    widget_id: WidgetId,
    observable: &O,
    kind: InvalidationKind,
) -> T
where
    O: Observable<T> + ?Sized,
{
    track(window_id, widget_id, observable, kind);
    observable.get()
}

pub(crate) fn track<T, O>(
    window_id: WindowId,
    widget_id: WidgetId,
    observable: &O,
    kind: InvalidationKind,
) where
    O: Observable<T> + ?Sized,
{
    subscribe(window_id, widget_id, observable, kind, false);
}

pub(crate) fn observe_structure<T, O>(window_id: WindowId, widget_id: WidgetId, observable: &O) -> T
where
    O: Observable<T> + ?Sized,
{
    subscribe(
        window_id,
        widget_id,
        observable,
        InvalidationKind::Measure,
        true,
    );
    observable.get()
}

fn subscribe<T, O>(
    window_id: WindowId,
    widget_id: WidgetId,
    observable: &O,
    kind: InvalidationKind,
    structure_only: bool,
) where
    O: Observable<T> + ?Sized,
{
    let key = WidgetSubscriptionKey {
        window_id,
        source_id: observable.source_id(),
        kind,
        structure_only,
    };
    let phase = record_observation(key, widget_id);
    if occupancy(widget_id).load(Ordering::Acquire) != 0 {
        let mut all = lock_subscriptions();
        if let Some(entries) = all.by_widget.get_mut(&widget_id) {
            if let Some(subscription) = entries.get_mut(&key) {
                subscription.phases.add(phase);
                return;
            }
            // A source and invalidation kind follow a widget between windows.
            let removed = entries.extract(|candidate, _| {
                candidate.window_id != window_id
                    && candidate.source_id == key.source_id
                    && candidate.kind == kind
            });
            if entries.len() == 0 {
                all.remove(widget_id);
            }
            drop(all);
            drop(removed);
        }
    }
    let hub = WINDOW_HUBS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&window_id)
        .and_then(Weak::upgrade);
    if let Some(hub) = hub {
        let weak_hub = Arc::downgrade(&hub);
        // Notifications can run on producer threads or inside application
        // callbacks. Scope membership must not acquire the registry lock.
        let observer_phases = matches!(kind, InvalidationKind::Paint | InvalidationKind::Semantics)
            .then(|| Arc::new(AtomicU8::new(phase)));
        let phases = match &observer_phases {
            Some(mask) => SubscriptionPhases::Shared(Arc::clone(mask)),
            None => SubscriptionPhases::Inline(phase),
        };
        let subscription = observable.subscribe(Observer::new(move |change| {
            if let Some(hub) = weak_hub.upgrade() {
                hub.enqueue(
                    widget_id,
                    kind,
                    change,
                    structure_only
                        || observer_phases.as_ref().is_some_and(|mask| {
                            is_local_output_observation(kind, mask.load(Ordering::Relaxed))
                        }),
                );
            }
        }));
        // Subscribe outside the lock. A reentrant subscribe may have
        // installed this key in the meantime.
        let mut all = lock_subscriptions();
        let entries = all.for_widget(widget_id);
        if let Some(existing) = entries.get_mut(&key) {
            existing.phases.add(phase);
        } else {
            entries.insert(
                key,
                WidgetSubscription {
                    _subscription: subscription,
                    phases,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_observers_survive_bucket_collisions_and_drop_with_the_pod() {
        use crate::{Widget, WidgetPod};
        use sui_reactive::Signal;

        struct Empty;
        impl Widget for Empty {}
        let window = WindowId::new(u64::MAX - 40);
        let hub = ReactiveInvalidationHub::new();
        register_window(window, &hub);
        let pod = WidgetPod::new(Empty);
        let widget = pod.id();
        let sibling = WidgetId::new(widget.get() + (1 << 63));
        let unused = WidgetId::new(sibling.get() - SUBSCRIPTION_BUCKETS as u64);
        assert!(std::ptr::eq(occupancy(widget), occupancy(sibling)));

        let source = Signal::new(0);
        let other = Signal::new(0);
        // Like an event/command read or a cloned context, this registration
        // does not set any observed phase on the pod.
        track(window, widget, &source, InvalidationKind::Paint);
        track(window, sibling, &other, InvalidationKind::Paint);
        track(window, sibling, &other, InvalidationKind::Paint);
        track(window, sibling, &source, InvalidationKind::Text);
        assert_eq!(subscription_count(sibling), 2);
        clear_widget(unused);
        clear_widget(sibling);
        assert_eq!(subscription_count(sibling), 0);
        assert_eq!(subscription_count(widget), 1);

        let writer = source.clone();
        std::thread::spawn(move || writer.set(1)).join().unwrap();
        let pending = hub.drain();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].1.widget_id, widget);
        assert!(!pending[0].2);
        drop(pod);
        assert_eq!(subscription_count(widget), 0);
        source.set(2);
        assert!(hub.drain().is_empty());
        unregister_window(window);
    }

    #[test]
    fn last_probe_removal_does_not_hide_another_widget_in_the_bucket() {
        use sui_reactive::Signal;
        let window = WindowId::new(u64::MAX - 41);
        let hub = ReactiveInvalidationHub::new();
        register_window(window, &hub);
        let first = WidgetId::new(u64::MAX - 41);
        let second = WidgetId::new(first.get() - SUBSCRIPTION_BUCKETS as u64);
        let source = Signal::new(0);
        let observed = Cell::new(0);
        track(window, first, &source, InvalidationKind::Text);
        for _ in 0..2 {
            {
                let _scope = ObservationScope::new(
                    window,
                    second,
                    ObservationPhase::MeasureProbe,
                    &observed,
                );
                track(window, second, &source, InvalidationKind::Text);
            }
            assert_eq!(subscription_count(second), 1);
            clear_probe_observations(second, &observed);
            assert_eq!(subscription_count(second), 0);
        }
        clear_widget(first);
        assert_eq!(subscription_count(first), 0);
        unregister_window(window);
    }

    #[test]
    fn phase_reconciliation_handles_inline_and_additional_sources() {
        use sui_reactive::Signal;
        let window = WindowId::new(u64::MAX - 12);
        let widget = WidgetId::new(u64::MAX - 12);
        let hub = ReactiveInvalidationHub::new();
        register_window(window, &hub);
        let observed = Cell::new(0);
        let sources = [Signal::new(0), Signal::new(0), Signal::new(0)];
        let measure = |indices: &[usize]| {
            let _scope =
                ObservationScope::new(window, widget, ObservationPhase::Measure, &observed);
            for &i in indices {
                track(window, widget, &sources[i], InvalidationKind::Text);
            }
        };
        measure(&[0, 0, 1]);
        assert_eq!(subscription_count(widget), 2);
        measure(&[1]);
        measure(&[2, 1, 2]);
        assert_eq!(subscription_count(widget), 2);
        for signal in &sources {
            signal.set(1);
        }
        let pending = hub.drain();
        assert_eq!(pending.len(), 2);
        assert!(
            pending
                .iter()
                .all(|(_, sample, local)| !local && sample.source_id != sources[0].source_id())
        );
        measure(&[]);
        assert_eq!(subscription_count(widget), 0);
        unregister_window(window);
    }

    #[test]
    fn moving_an_observer_between_windows_releases_the_old_subscription_outside_the_lock() {
        struct OnRelease(WidgetId, Arc<AtomicBool>);
        impl Drop for OnRelease {
            fn drop(&mut self) {
                // The release hook may reenter the registry.
                assert_eq!(subscription_count(self.0), 0);
                self.1.store(true, Ordering::Relaxed);
            }
        }
        struct Source(WidgetId, SourceId, Arc<AtomicBool>);
        impl Observable<()> for Source {
            fn source_id(&self) -> SourceId {
                self.1
            }
            fn source_name(&self) -> Arc<str> {
                "test".into()
            }
            fn get(&self) {}
            fn subscribe(&self, observer: Observer) -> Subscription {
                Subscription::with_release(observer, OnRelease(self.0, self.2.clone()))
            }
        }
        let widget = WidgetId::new(u64::MAX - 13);
        let a = WindowId::new(u64::MAX - 13);
        let b = WindowId::new(u64::MAX - 14);
        let hub = ReactiveInvalidationHub::new();
        register_window(a, &hub);
        register_window(b, &hub);
        let released = Arc::new(AtomicBool::new(false));
        let source = Source(widget, SourceId::new(), released.clone());
        track(a, widget, &source, InvalidationKind::Measure);
        assert!(!released.load(Ordering::Relaxed));
        track(b, widget, &source, InvalidationKind::Measure);
        assert!(released.load(Ordering::Relaxed));
        assert_eq!(subscription_count(widget), 1);
        clear_widget(widget);
        unregister_window(a);
        unregister_window(b);
    }

    #[test]
    fn pending_invalidation_keeps_the_newest_version() {
        let hub = ReactiveInvalidationHub::new();
        let widget_id = WidgetId::new(1);
        let source_id = SourceId::new();
        let change = |version| Change {
            source_id,
            source_name: Arc::from("racing"),
            version,
        };
        hub.enqueue(widget_id, InvalidationKind::Paint, change(3), true);
        // A slower writer's earlier change arrives second.
        hub.enqueue(widget_id, InvalidationKind::Paint, change(2), true);
        let drained = hub.drain();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].1.version, 3);
    }
}
