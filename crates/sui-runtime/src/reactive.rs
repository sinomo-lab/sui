use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock, RwLock, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

use rustc_hash::FxHashMap;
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

fn window_hubs() -> &'static RwLock<HashMap<WindowId, Weak<ReactiveInvalidationHub>>> {
    static WINDOW_HUBS: OnceLock<RwLock<HashMap<WindowId, Weak<ReactiveInvalidationHub>>>> =
        OnceLock::new();
    WINDOW_HUBS.get_or_init(|| RwLock::new(HashMap::new()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WidgetSubscriptionKey {
    window_id: WindowId,
    source_id: SourceId,
    kind: InvalidationKind,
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
    phases: Arc<AtomicU8>,
}

struct ObservationFrame {
    window_id: WindowId,
    widget_id: WidgetId,
    phase: u8,
    observed: bool,
    // Only a rerun of a committed phase needs a list of reads to reconcile.
    reads: Option<Vec<WidgetSubscriptionKey>>,
}

thread_local! {
    static OBSERVATIONS: RefCell<Vec<ObservationFrame>> = const { RefCell::new(Vec::new()) };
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
                reads: (observed_phases.get() & phase.bit() != 0
                    && phase.bit() & PROBE_PHASES == 0)
                    .then(Vec::new),
            })
        });
        Self { observed_phases }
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
        let removed = {
            let mut all = widget_subscriptions()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(subscriptions) = all.get_mut(&frame.widget_id) else {
                return;
            };
            let mut stale = Vec::new();
            for (key, subscription) in subscriptions.iter_mut() {
                if key.window_id == frame.window_id && !reads.contains(key) {
                    subscription
                        .phases
                        .fetch_and(!frame.phase, Ordering::Relaxed);
                }
                if subscription.phases.load(Ordering::Relaxed) == 0 {
                    stale.push(*key);
                }
            }
            let removed = stale
                .into_iter()
                .filter_map(|key| subscriptions.remove(&key))
                .collect::<Vec<_>>();
            if subscriptions.is_empty() {
                all.remove(&frame.widget_id);
            }
            removed
        };
        // Observer closures can own user values with destructors. Drop them
        // outside the registry lock, just like invoking callbacks.
        drop(removed);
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
        if let Some(reads) = &mut frame.reads
            && !reads.contains(&key)
        {
            reads.push(key);
        }
        frame.phase
    })
}

/// Each widget's subscriptions. Paint reads this once for every value a
/// widget follows, so its keys, which are plain ids, take the cheap hash.
type WidgetSubscriptions =
    FxHashMap<WidgetId, FxHashMap<WidgetSubscriptionKey, WidgetSubscription>>;

fn widget_subscriptions() -> &'static Mutex<WidgetSubscriptions> {
    static WIDGET_SUBSCRIPTIONS: OnceLock<Mutex<WidgetSubscriptions>> = OnceLock::new();
    WIDGET_SUBSCRIPTIONS.get_or_init(|| Mutex::new(FxHashMap::default()))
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
    window_hubs()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(window_id, Arc::downgrade(hub));
}

pub(crate) fn unregister_window(window_id: WindowId) {
    window_hubs()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&window_id);
}

pub(crate) fn clear_widget(widget_id: WidgetId) {
    let removed = widget_subscriptions()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&widget_id);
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
    let removed = {
        let mut all = widget_subscriptions()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(subscriptions) = all.get_mut(&widget_id) else {
            return;
        };
        let mut stale = Vec::new();
        for (key, subscription) in subscriptions.iter_mut() {
            subscription.phases.fetch_and(!phases, Ordering::Relaxed);
            if subscription.phases.load(Ordering::Relaxed) == 0 {
                stale.push(*key);
            }
        }
        let removed = stale
            .into_iter()
            .filter_map(|key| subscriptions.remove(&key))
            .collect::<Vec<_>>();
        if subscriptions.is_empty() {
            all.remove(&widget_id);
        }
        removed
    };
    drop(removed);
}

#[cfg(test)]
pub(crate) fn subscription_count(widget_id: WidgetId) -> usize {
    widget_subscriptions()
        .lock()
        .unwrap()
        .get(&widget_id)
        .map_or(0, FxHashMap::len)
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
    let key = WidgetSubscriptionKey {
        window_id,
        source_id: observable.source_id(),
        kind,
    };
    let phase = record_observation(key, widget_id);
    let subscribed = {
        let mut all_subscriptions = widget_subscriptions()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A widget holds a source's subscription for one window at a time:
        // subscribing below first drops the one another window left. So a
        // subscription found for this window has none to drop beside it,
        // and a read that repeats, as on every paint, stops here.
        if let Some(subscription) = all_subscriptions
            .get_mut(&widget_id)
            .and_then(|subscriptions| subscriptions.get_mut(&key))
        {
            subscription.phases.fetch_or(phase, Ordering::Relaxed);
            true
        } else {
            all_subscriptions
                .entry(widget_id)
                .or_default()
                .retain(|candidate, _| {
                    candidate.window_id == window_id
                        || candidate.source_id != key.source_id
                        || candidate.kind != kind
                });
            false
        }
    };

    if !subscribed {
        let hub = window_hubs()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&window_id)
            .and_then(Weak::upgrade);
        if let Some(hub) = hub {
            let weak_hub = Arc::downgrade(&hub);
            // Notifications can run on producer threads or inside application
            // callbacks. Scope membership must not acquire the registry lock.
            let phases = Arc::new(AtomicU8::new(phase));
            let observer_phases = Arc::clone(&phases);
            let subscription = observable.subscribe(Observer::new(move |change| {
                if let Some(hub) = weak_hub.upgrade() {
                    hub.enqueue(
                        widget_id,
                        kind,
                        change,
                        is_local_output_observation(kind, observer_phases.load(Ordering::Relaxed)),
                    );
                }
            }));
            widget_subscriptions()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(widget_id)
                .or_default()
                .entry(key)
                .and_modify(|existing| {
                    existing.phases.fetch_or(phase, Ordering::Relaxed);
                })
                .or_insert(WidgetSubscription {
                    _subscription: subscription,
                    phases,
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
