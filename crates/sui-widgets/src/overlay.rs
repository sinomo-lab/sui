use crate::draw::inset_rect_evenly;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use sui_core::{
    Color, Event, InvalidationKind, Path, Rect, SemanticsLiveRegion, SemanticsNode, SemanticsRole,
    Size, TimerToken, WakeEvent, WidgetId,
};
use sui_layout::Constraints;
use sui_reactive::Signal;
use sui_runtime::{
    ArrangeCtx, Command, EventCtx, FrameClock, LayerOptions, MeasureCtx, Motion,
    OverlayDismissPolicy, OverlayFocusBehavior, OverlayKind, OverlayOptions, PaintBoundaryMode,
    PaintCtx, REACTIVE_CHANGED, SemanticsCtx, SingleChild, StackHostOptions, StackSurfaceOptions,
    Widget, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor, motion_policy,
};
use sui_scene::{Border, LayerCompositionMode};

use crate::controls::draw_icon_glyph;
use crate::{DefaultTheme, IconGlyph, SemanticTone, WidgetTheme};

use sui_core::Point;

/// Defines an independent overlay stacking root.
///
/// Windows are stacking hosts automatically. Use this widget for embedded
/// viewports or independently ordered workspace regions; focus and dismissal
/// remain coordinated by the containing window's overlay manager.
pub struct OverlayHost {
    child: SingleChild,
}

impl OverlayHost {
    pub fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            child: SingleChild::new(child),
        }
    }

    pub fn child_pod(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }
}

impl Widget for OverlayHost {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn stack_host_options(&self) -> Option<StackHostOptions> {
        Some(StackHostOptions::default())
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlaySide {
    Top,
    Bottom,
    Left,
    Right,
}

impl OverlaySide {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlayAlignment {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OverlayPlacement {
    pub side: OverlaySide,
    pub alignment: OverlayAlignment,
}

impl OverlayPlacement {
    pub const TOP_START: Self = Self::new(OverlaySide::Top, OverlayAlignment::Start);
    pub const TOP_CENTER: Self = Self::new(OverlaySide::Top, OverlayAlignment::Center);
    pub const TOP_END: Self = Self::new(OverlaySide::Top, OverlayAlignment::End);
    pub const BOTTOM_START: Self = Self::new(OverlaySide::Bottom, OverlayAlignment::Start);
    pub const BOTTOM_CENTER: Self = Self::new(OverlaySide::Bottom, OverlayAlignment::Center);
    pub const BOTTOM_END: Self = Self::new(OverlaySide::Bottom, OverlayAlignment::End);
    pub const LEFT_START: Self = Self::new(OverlaySide::Left, OverlayAlignment::Start);
    pub const LEFT_CENTER: Self = Self::new(OverlaySide::Left, OverlayAlignment::Center);
    pub const LEFT_END: Self = Self::new(OverlaySide::Left, OverlayAlignment::End);
    pub const RIGHT_START: Self = Self::new(OverlaySide::Right, OverlayAlignment::Start);
    pub const RIGHT_CENTER: Self = Self::new(OverlaySide::Right, OverlayAlignment::Center);
    pub const RIGHT_END: Self = Self::new(OverlaySide::Right, OverlayAlignment::End);

    pub const fn new(side: OverlaySide, alignment: OverlayAlignment) -> Self {
        Self { side, alignment }
    }

    pub const fn flipped(self) -> Self {
        Self::new(self.side.opposite(), self.alignment)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayCollisionPolicy {
    pub flip: bool,
    pub shift: bool,
    pub resize: bool,
}

impl OverlayCollisionPolicy {
    pub const NONE: Self = Self {
        flip: false,
        shift: false,
        resize: false,
    };

    pub const ADAPTIVE: Self = Self {
        flip: true,
        shift: true,
        resize: true,
    };
}

impl Default for OverlayCollisionPolicy {
    fn default() -> Self {
        Self::ADAPTIVE
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayPlacementRequest {
    pub anchor: Rect,
    pub overlay_size: Size,
    pub viewport: Rect,
    pub preferred: OverlayPlacement,
    pub fallbacks: Vec<OverlayPlacement>,
    pub gap: f32,
    pub margin: f32,
    pub collision: OverlayCollisionPolicy,
}

impl OverlayPlacementRequest {
    pub fn new(
        anchor: Rect,
        overlay_size: Size,
        viewport: Rect,
        preferred: OverlayPlacement,
    ) -> Self {
        Self {
            anchor,
            overlay_size,
            viewport,
            preferred,
            fallbacks: Vec::new(),
            gap: 0.0,
            margin: 4.0,
            collision: OverlayCollisionPolicy::ADAPTIVE,
        }
    }

    pub fn fallbacks(mut self, fallbacks: impl IntoIterator<Item = OverlayPlacement>) -> Self {
        self.fallbacks = fallbacks.into_iter().collect();
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    pub fn margin(mut self, margin: f32) -> Self {
        self.margin = margin.max(0.0);
        self
    }

    pub fn collision(mut self, collision: OverlayCollisionPolicy) -> Self {
        self.collision = collision;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayPlacementResult {
    pub bounds: Rect,
    pub placement: OverlayPlacement,
    pub shifted: bool,
    pub resized: bool,
    pub overflow: f32,
}

/// Place an overlay relative to an anchor while keeping it inside a viewport.
///
/// Candidates are evaluated before shifting so an actually fitting fallback
/// wins over a preferred side that would need a large corrective movement.
pub fn place_overlay(request: &OverlayPlacementRequest) -> OverlayPlacementResult {
    if !request.viewport.width().is_finite()
        || !request.viewport.height().is_finite()
        || request.viewport.width() <= 0.0
        || request.viewport.height() <= 0.0
    {
        return OverlayPlacementResult {
            bounds: placement_rect(
                request.anchor,
                request.overlay_size,
                request.preferred,
                request.gap,
            ),
            placement: request.preferred,
            shifted: false,
            resized: false,
            overflow: 0.0,
        };
    }
    let safe_viewport = inset_rect_evenly(request.viewport, request.margin);
    let mut size = request.overlay_size;
    let mut resized = false;
    if request.collision.resize {
        let next = Size::new(
            size.width.min(safe_viewport.width()).max(0.0),
            size.height.min(safe_viewport.height()).max(0.0),
        );
        resized = next != size;
        size = next;
    }

    let mut candidates = vec![request.preferred];
    candidates.extend(request.fallbacks.iter().copied());
    if request.collision.flip {
        let flipped = request.preferred.flipped();
        if !candidates.contains(&flipped) {
            candidates.push(flipped);
        }
    }

    let mut best = None::<(usize, f32, Rect, OverlayPlacement)>;
    for (index, placement) in candidates.into_iter().enumerate() {
        let raw = placement_rect(request.anchor, size, placement, request.gap);
        let overflow = overflow_amount(raw, safe_viewport);
        let score = overflow + index as f32 * 0.001;
        if best
            .as_ref()
            .is_none_or(|(_, best_score, _, _)| score < *best_score)
        {
            best = Some((index, score, raw, placement));
        }
    }

    let (_, _, raw, placement) = best.unwrap_or((0, 0.0, Rect::ZERO, request.preferred));
    let overflow = overflow_amount(raw, safe_viewport);
    let bounds = if request.collision.shift {
        shift_inside(raw, safe_viewport)
    } else {
        raw
    };
    OverlayPlacementResult {
        bounds,
        placement,
        shifted: bounds.origin != raw.origin,
        resized,
        overflow,
    }
}

fn placement_rect(anchor: Rect, size: Size, placement: OverlayPlacement, gap: f32) -> Rect {
    let (x, y) = match placement.side {
        OverlaySide::Top | OverlaySide::Bottom => {
            let x = match placement.alignment {
                OverlayAlignment::Start => anchor.x(),
                OverlayAlignment::Center => anchor.x() + (anchor.width() - size.width) * 0.5,
                OverlayAlignment::End => anchor.max_x() - size.width,
            };
            let y = if placement.side == OverlaySide::Top {
                anchor.y() - gap - size.height
            } else {
                anchor.max_y() + gap
            };
            (x, y)
        }
        OverlaySide::Left | OverlaySide::Right => {
            let y = match placement.alignment {
                OverlayAlignment::Start => anchor.y(),
                OverlayAlignment::Center => anchor.y() + (anchor.height() - size.height) * 0.5,
                OverlayAlignment::End => anchor.max_y() - size.height,
            };
            let x = if placement.side == OverlaySide::Left {
                anchor.x() - gap - size.width
            } else {
                anchor.max_x() + gap
            };
            (x, y)
        }
    };
    Rect::new(x, y, size.width, size.height)
}

fn overflow_amount(rect: Rect, viewport: Rect) -> f32 {
    (viewport.x() - rect.x()).max(0.0)
        + (rect.max_x() - viewport.max_x()).max(0.0)
        + (viewport.y() - rect.y()).max(0.0)
        + (rect.max_y() - viewport.max_y()).max(0.0)
}

fn shift_inside(rect: Rect, viewport: Rect) -> Rect {
    let max_x = (viewport.max_x() - rect.width()).max(viewport.x());
    let max_y = (viewport.max_y() - rect.height()).max(viewport.y());
    Rect::from_origin_size(
        Point::new(
            rect.x().clamp(viewport.x(), max_x),
            rect.y().clamp(viewport.y(), max_y),
        ),
        rect.size,
    )
}

static NEXT_NOTIFICATION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotificationId(u64);

impl NotificationId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationUrgency {
    Polite,
    Assertive,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransientNotification {
    pub id: NotificationId,
    pub title: String,
    pub message: String,
    pub duration: Option<f64>,
    pub urgency: NotificationUrgency,
    /// What kind of news this is; see [`TransientNotification::tone`].
    pub tone: SemanticTone,
    /// Drawn ahead of the title; see [`TransientNotification::icon`].
    pub icon: Option<IconGlyph>,
}

impl Default for TransientNotification {
    /// An empty notification with a fresh identifier.
    fn default() -> Self {
        Self::new("", "")
    }
}

impl TransientNotification {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: NotificationId(NEXT_NOTIFICATION_ID.fetch_add(1, Ordering::Relaxed)),
            title: title.into(),
            message: message.into(),
            duration: Some(5.0),
            urgency: NotificationUrgency::Polite,
            tone: SemanticTone::Neutral,
            icon: None,
        }
    }

    /// Expire the notification after `seconds`; the host treats a negative
    /// or non-finite time as zero.
    pub fn duration(mut self, seconds: f64) -> Self {
        self.duration = Some(seconds);
        self
    }

    pub fn persistent(mut self) -> Self {
        self.duration = None;
        self
    }

    /// How assistive technology announces the notification. Urgency does not
    /// change how it looks; use [`Self::tone`] for that.
    pub fn urgency(mut self, urgency: NotificationUrgency) -> Self {
        self.urgency = urgency;
        self
    }

    /// Marks the notification as, say, a success or a failure. A tone other
    /// than neutral shows as a dot in the tone's color ahead of the title, or
    /// colors the [`Self::icon`] when there is one.
    pub fn tone(mut self, tone: SemanticTone) -> Self {
        self.tone = tone;
        self
    }

    /// Draws `icon` ahead of the title, in the color of the [`Self::tone`].
    /// The icon of a neutral notification takes the title's color.
    pub fn icon(mut self, icon: IconGlyph) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[derive(Default)]
struct NotificationCenterInner {
    revision: u64,
    notifications: Vec<TransientNotification>,
}

/// Thread-safe producer for transient, window-hosted notifications.
#[derive(Clone)]
pub struct NotificationCenter {
    inner: Arc<Mutex<NotificationCenterInner>>,
    revision: Signal<u64>,
}

impl NotificationCenter {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(NotificationCenterInner::default())),
            revision: Signal::named("NotificationCenter", 0),
        }
    }

    pub fn push(&self, notification: TransientNotification) -> NotificationId {
        let id = notification.id;
        let revision = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.notifications.push(notification);
            inner.revision = inner.revision.wrapping_add(1);
            inner.revision
        };
        self.revision.set(revision);
        id
    }

    pub fn notify(&self, title: impl Into<String>, message: impl Into<String>) -> NotificationId {
        self.push(TransientNotification::new(title, message))
    }

    pub fn dismiss(&self, id: NotificationId) -> bool {
        let (changed, revision) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let before = inner.notifications.len();
            inner
                .notifications
                .retain(|notification| notification.id != id);
            let changed = before != inner.notifications.len();
            if changed {
                inner.revision = inner.revision.wrapping_add(1);
            }
            (changed, inner.revision)
        };
        if changed {
            self.revision.set(revision);
        }
        changed
    }

    pub fn clear(&self) -> bool {
        let (changed, revision) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed = !inner.notifications.is_empty();
            inner.notifications.clear();
            if changed {
                inner.revision = inner.revision.wrapping_add(1);
            }
            (changed, inner.revision)
        };
        if changed {
            self.revision.set(revision);
        }
        changed
    }

    pub fn snapshot(&self) -> Vec<TransientNotification> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .notifications
            .clone()
    }
}

impl Default for NotificationCenter {
    fn default() -> Self {
        Self::new()
    }
}

/// How far a notification slides in from, toward the window edge.
const TOAST_SLIDE: f32 = 24.0;
/// The space inside a toast's left and right edges.
const TOAST_PADDING_X: f32 = 12.0;
/// The space above and below a toast's text. With the leading inside a line
/// of text, this looks as wide as the space at the sides.
const TOAST_PADDING_Y: f32 = 10.0;
const TOAST_ICON_SIZE: f32 = 16.0;
const TOAST_TONE_DOT_SIZE: f32 = 8.0;
/// Between the icon or tone dot and the text.
const TOAST_LEADING_GAP: f32 = 8.0;
/// Between the title and the message under it.
const TOAST_LINE_GAP: f32 = 4.0;

/// A notification on screen: arriving, shown, or leaving.
struct Toast {
    notification: TransientNotification,
    /// 0 gone, 1 shown.
    presence: Motion<f32>,
    /// Where the toast is stacked, below the host's top; it glides when
    /// others arrive or leave.
    y: Motion<f32>,
    frame: Rect,
    positioned: bool,
    leaving: bool,
}

impl Toast {
    fn new(notification: TransientNotification) -> Self {
        Self {
            notification,
            presence: Motion::new(0.0),
            y: Motion::new(0.0).movement(),
            frame: Rect::ZERO,
            positioned: false,
            leaving: false,
        }
    }

    fn is_gone(&self, clock: &impl FrameClock) -> bool {
        self.leaving && !self.presence.is_animating(clock) && self.presence.get(clock) <= 1.0e-4
    }
}

/// Window-level visual and semantic host for a [`NotificationCenter`].
///
/// Notifications slide in at the window's edge, stack in arrival order, and
/// fade out when dismissed or expired while the rest glide into place.
pub struct NotificationHost {
    center: NotificationCenter,
    notifications: Vec<TransientNotification>,
    toasts: Vec<Toast>,
    timers: HashMap<TimerToken, NotificationId>,
    scheduled: HashMap<NotificationId, TimerToken>,
    frames: Vec<(NotificationId, Rect)>,
    theme: WidgetTheme,
    width: f32,
    margin: f32,
    gap: f32,
    /// Pinned and laid out in flow; see [`NotificationHost::show_inline`].
    inline: bool,
}

impl NotificationHost {
    pub fn new(center: NotificationCenter) -> Self {
        Self {
            center,
            notifications: Vec::new(),
            toasts: Vec::new(),
            timers: HashMap::new(),
            scheduled: HashMap::new(),
            frames: Vec::new(),
            theme: WidgetTheme::default(),
            width: 340.0,
            margin: 16.0,
            gap: 8.0,
            inline: false,
        }
    }

    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    /// Resolve the theme each time the host lays out.
    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(120.0);
        self
    }

    /// Lays the notifications out in flow as a stack of this widget's own
    /// size, without the window margin, entrance animation, or expiry,
    /// instead of floating them at the window's edge in the overlay stack.
    /// Widget galleries and documentation use this to show notifications
    /// beside other content.
    pub fn show_inline(mut self) -> Self {
        self.inline = true;
        self
    }

    fn sync(&mut self, ctx: &mut EventCtx) {
        self.notifications = self.center.snapshot();
        let active = self
            .notifications
            .iter()
            .map(|notification| notification.id)
            .collect::<Vec<_>>();
        let obsolete = self
            .scheduled
            .keys()
            .copied()
            .filter(|id| !active.contains(id))
            .collect::<Vec<_>>();
        for id in obsolete {
            if let Some(token) = self.scheduled.remove(&id) {
                self.timers.remove(&token);
                ctx.cancel_timer(token);
            }
        }
        for notification in &self.notifications {
            if self.inline {
                // Pinned notifications stay until they are dismissed.
                break;
            }
            let Some(duration) = notification.duration else {
                continue;
            };
            if self.scheduled.contains_key(&notification.id) {
                continue;
            }
            let duration = if duration.is_finite() {
                duration.max(0.0)
            } else {
                0.0
            };
            let token = ctx.schedule_timer_after(duration);
            self.scheduled.insert(notification.id, token);
            self.timers.insert(token, notification.id);
        }
        ctx.request_measure();
        ctx.request_paint();
        ctx.request_semantics();
    }

    /// A toast is as tall as its text, so the space above and below the text
    /// is the same for every notification and every text size.
    fn notification_height(&self, notification: &TransientNotification) -> f32 {
        let theme = self.theme.get();
        let title = theme.body_text_style().line_height;
        let text = if notification.message.is_empty() {
            title
        } else {
            title + TOAST_LINE_GAP + theme.placeholder_text_style().line_height
        };
        (text + TOAST_PADDING_Y * 2.0).round()
    }

    /// Bring toasts in step with the notifications: new ones arrive, removed
    /// ones start leaving, and finished ones go.
    fn reconcile_toasts(&mut self, ctx: &mut MeasureCtx) {
        let motion = self.theme.get().motion;
        if self.inline {
            // In flow, toasts come and go with the layout instead of fading.
            let notifications = &self.notifications;
            self.toasts.retain(|toast| {
                notifications
                    .iter()
                    .any(|notification| notification.id == toast.notification.id)
            });
        }
        for toast in &mut self.toasts {
            let current = self
                .notifications
                .iter()
                .find(|notification| notification.id == toast.notification.id);
            match current {
                Some(notification) => {
                    toast.notification = notification.clone();
                    if toast.leaving {
                        toast.leaving = false;
                        ctx.animate(&mut toast.presence, 1.0, motion.entrance_spec());
                    }
                }
                None if !toast.leaving => {
                    toast.leaving = true;
                    if ctx.animate(&mut toast.presence, 0.0, motion.exit_spec())
                        && let Some(until) = toast.presence.end_time()
                    {
                        ctx.track_motion_end(until, InvalidationKind::Measure);
                    }
                }
                None => {}
            }
        }
        for notification in &self.notifications {
            if self
                .toasts
                .iter()
                .all(|toast| toast.notification.id != notification.id)
            {
                let mut toast = Toast::new(notification.clone());
                if self.inline {
                    toast.presence.jump_to(1.0);
                } else {
                    ctx.animate(&mut toast.presence, 1.0, motion.entrance_spec());
                }
                self.toasts.push(toast);
            }
        }
        self.toasts.retain(|toast| !toast.is_gone(ctx));
    }

    /// The height of the stacked toasts that are not leaving.
    fn stack_height(&self) -> f32 {
        let mut height = 0.0;
        for toast in self.toasts.iter().filter(|toast| !toast.leaving) {
            if height > 0.0 {
                height += self.gap;
            }
            height += self.notification_height(&toast.notification);
        }
        height
    }
}

impl Widget for NotificationHost {
    fn command(&mut self, ctx: &mut EventCtx, command: &Command<'_>) {
        if command.is(REACTIVE_CHANGED) {
            self.sync(ctx);
            ctx.set_handled();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        match event {
            Event::Wake(WakeEvent::AnimationFrame { .. }) => {
                self.sync(ctx);
                ctx.set_handled();
            }
            Event::Wake(WakeEvent::Timer { token, .. }) => {
                if let Some(id) = self.timers.remove(token) {
                    self.scheduled.remove(&id);
                    self.center.dismiss(id);
                    self.sync(ctx);
                    ctx.set_handled();
                }
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let _ = ctx.observe(&self.center.revision);
        self.notifications = self.center.snapshot();
        self.reconcile_toasts(ctx);
        if self.inline {
            return constraints.clamp(Size::new(self.width, self.stack_height()));
        }
        if self.notifications.iter().any(|notification| {
            notification.duration.is_some() && !self.scheduled.contains_key(&notification.id)
        }) {
            ctx.request_animation_frame();
        }
        constraints.clamp(Size::new(
            if constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                self.width + self.margin * 2.0
            },
            if constraints.max.height.is_finite() {
                constraints.max.height
            } else {
                480.0
            },
        ))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        self.frames.clear();
        let margin = if self.inline { 0.0 } else { self.margin };
        let width = self.width.min((bounds.width() - margin * 2.0).max(0.0));
        let x = if self.inline {
            bounds.x()
        } else {
            bounds.max_x() - margin - width
        };
        let glide = self.theme.get().motion.layout_spec();
        let mut y = bounds.y() + margin;
        for index in 0..self.toasts.len() {
            if self.toasts[index].leaving {
                // Leaving toasts fade where they are; the rest close up.
                continue;
            }
            let height = self.notification_height(&self.toasts[index].notification);
            let toast = &mut self.toasts[index];
            let top = y - bounds.y();
            if toast.positioned && !self.inline {
                ctx.animate(&mut toast.y, top, glide);
            } else {
                toast.y.jump_to(top);
                toast.positioned = true;
            }
            toast.frame = Rect::new(x, y, width, height);
            self.frames.push((toast.notification.id, toast.frame));
            y += height + self.gap;
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let theme = self.theme.get();
        let metrics = theme.metrics;
        let policy = motion_policy();
        let top = ctx.bounds().y();
        for toast in &self.toasts {
            let presence = toast.presence.get(ctx).clamp(0.0, 1.0);
            if presence <= 1.0e-4 {
                continue;
            }
            let notification = &toast.notification;
            let fade = |color: Color| color.with_alpha(color.alpha * presence);
            let slide = TOAST_SLIDE * policy.entrance_offset(presence);
            let frame = &Rect::new(
                toast.frame.x() + slide,
                top + toast.y.get(ctx),
                toast.frame.width(),
                toast.frame.height(),
            );
            let mut title_style = theme.body_text_style();
            title_style.color = fade(title_style.color);
            let mut message_style = theme.placeholder_text_style();
            message_style.color = fade(message_style.color);
            ctx.fill_rrect_bordered(
                *frame,
                [metrics.corner_radius; 4],
                fade(theme.palette.surface_raised),
                Border {
                    width: metrics.border_width,
                    color: fade(theme.palette.border),
                },
            );
            // The icon, or else the tone dot, sits beside the title's line;
            // the title and message share the column after it.
            let title_y = frame.y() + TOAST_PADDING_Y;
            let leading = |side: f32| {
                Rect::new(
                    frame.x() + TOAST_PADDING_X,
                    title_y + (title_style.line_height - side) * 0.5,
                    side,
                    side,
                )
            };
            let mut text_x = frame.x() + TOAST_PADDING_X;
            if let Some(icon) = notification.icon {
                let slot = leading(TOAST_ICON_SIZE);
                // A neutral icon takes the title's ink.
                let ink = if notification.tone == SemanticTone::Neutral {
                    theme.palette.text
                } else {
                    theme.semantic_tone_color(notification.tone)
                };
                draw_icon_glyph(ctx, icon, slot, fade(ink));
                text_x = slot.max_x() + TOAST_LEADING_GAP;
            } else if notification.tone != SemanticTone::Neutral {
                let slot = leading(TOAST_TONE_DOT_SIZE);
                ctx.fill(
                    Path::circle(
                        Point::new(
                            slot.x() + slot.width() * 0.5,
                            slot.y() + slot.height() * 0.5,
                        ),
                        slot.width() * 0.5,
                    ),
                    fade(theme.semantic_tone_color(notification.tone)),
                );
                text_x = slot.max_x() + TOAST_LEADING_GAP;
            }
            let title_rect = Rect::new(
                text_x,
                title_y,
                (frame.max_x() - TOAST_PADDING_X - text_x).max(0.0),
                title_style.line_height,
            );
            ctx.draw_text(title_rect, notification.title.clone(), title_style.clone());
            if !notification.message.is_empty() {
                let message_rect = Rect::new(
                    title_rect.x(),
                    title_rect.max_y() + TOAST_LINE_GAP,
                    title_rect.width(),
                    message_style.line_height,
                );
                ctx.draw_text(
                    message_rect,
                    notification.message.clone(),
                    message_style.clone(),
                );
            }
        }
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: if self.toasts.is_empty() || self.inline {
                LayerCompositionMode::Normal
            } else {
                LayerCompositionMode::Overlay
            },
        }
    }

    fn stack_surface_options(&self) -> Option<StackSurfaceOptions> {
        (!self.toasts.is_empty() && !self.inline).then_some(StackSurfaceOptions {
            transient: true,
            hit_test: false,
            ..StackSurfaceOptions::default()
        })
    }

    fn overlay_options(&self) -> Option<OverlayOptions> {
        (!self.toasts.is_empty() && !self.inline).then_some(
            OverlayOptions::new(OverlayKind::Notification)
                .dismiss(OverlayDismissPolicy::NONE)
                .focus(OverlayFocusBehavior::NONE),
        )
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for notification in &self.notifications {
            let Some((_, frame)) = self.frames.iter().find(|(id, _)| *id == notification.id) else {
                continue;
            };
            let mut node = SemanticsNode::new(
                WidgetId::new((1_u64 << 62) | notification.id.get()),
                SemanticsRole::Status,
                *frame,
            );
            node.parent = Some(ctx.widget_id());
            node.name = Some(notification.title.clone());
            node.description =
                (!notification.message.is_empty()).then(|| notification.message.clone());
            node.live_region = Some(match notification.urgency {
                NotificationUrgency::Polite => SemanticsLiveRegion::Polite,
                NotificationUrgency::Assertive => SemanticsLiveRegion::Assertive,
            });
            ctx.push(node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sui_runtime::{Application, Runtime, WindowBuilder};

    /// How tall a toast is in `theme`: its title, and its message 4 under it,
    /// with 10 above and below.
    fn toast_height(theme: &DefaultTheme, has_message: bool) -> f32 {
        let line = theme.body_text_style().line_height;
        if has_message {
            10.0 + line + 4.0 + line + 10.0
        } else {
            10.0 + line + 10.0
        }
    }

    #[test]
    fn placement_flips_before_shifting_when_the_other_side_fits() {
        let result = place_overlay(
            &OverlayPlacementRequest::new(
                Rect::new(80.0, 170.0, 40.0, 20.0),
                Size::new(100.0, 70.0),
                Rect::new(0.0, 0.0, 240.0, 200.0),
                OverlayPlacement::BOTTOM_START,
            )
            .gap(4.0),
        );
        assert_eq!(result.placement, OverlayPlacement::TOP_START);
        assert_eq!(result.bounds, Rect::new(80.0, 96.0, 100.0, 70.0));
        assert!(!result.shifted);
    }

    #[test]
    fn placement_shifts_and_resizes_inside_safe_viewport() {
        let result = place_overlay(
            &OverlayPlacementRequest::new(
                Rect::new(190.0, 90.0, 10.0, 10.0),
                Size::new(260.0, 140.0),
                Rect::new(0.0, 0.0, 200.0, 120.0),
                OverlayPlacement::RIGHT_START,
            )
            .margin(8.0),
        );
        assert_eq!(result.bounds, Rect::new(8.0, 8.0, 184.0, 104.0));
        assert!(result.resized);
        assert!(result.shifted);
    }

    #[test]
    fn notification_host_exposes_live_status_and_expires_it() {
        let center = NotificationCenter::new();
        let mut runtime = Application::new()
            .window(
                WindowBuilder::new()
                    .title("Notifications")
                    .root(NotificationHost::new(center.clone())),
            )
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        let initial = runtime.render(window_id).unwrap();
        assert!(
            initial
                .semantics
                .iter()
                .all(|node| node.role != SemanticsRole::Status)
        );

        center.push(
            TransientNotification::new("Upload complete", "artifact.zip is ready")
                .duration(0.05)
                .urgency(NotificationUrgency::Assertive),
        );
        let _ = runtime.render(window_id).unwrap();
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        let shown = runtime.render(window_id).unwrap();
        let status = shown
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Status)
            .expect("notification status semantics");
        assert_eq!(status.name.as_deref(), Some("Upload complete"));
        assert_eq!(status.live_region, Some(SemanticsLiveRegion::Assertive));
        assert_eq!(
            runtime.overlay_snapshot(window_id).unwrap().overlays.len(),
            1
        );

        runtime.tick(0.06);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        let expired = runtime.render(window_id).unwrap();
        assert!(
            expired
                .semantics
                .iter()
                .all(|node| node.role != SemanticsRole::Status)
        );
        // The toast fades out before the host leaves the overlay stack.
        assert_eq!(
            runtime.overlay_snapshot(window_id).unwrap().overlays.len(),
            1
        );
        runtime.tick(0.06 + DefaultTheme::default().motion.exit_spec().duration() + 0.01);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        runtime.render(window_id).unwrap();
        assert!(
            runtime
                .overlay_snapshot(window_id)
                .unwrap()
                .overlays
                .is_empty()
        );
        assert_eq!(runtime.next_wakeup_time(window_id).unwrap(), None);
    }

    #[test]
    fn remaining_notifications_glide_up_when_one_leaves() {
        let center = NotificationCenter::new();
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(NotificationHost::new(center.clone())))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        runtime
            .handle_event(
                window_id,
                Event::Window(sui_core::WindowEvent::Resized(Size::new(400.0, 400.0))),
            )
            .unwrap();
        let first = center.push(TransientNotification::new("First", "").persistent());
        center.push(TransientNotification::new("Second", "").persistent());
        runtime.render(window_id).unwrap();
        let status_top = |runtime: &Runtime, name: &str| {
            runtime
                .semantics(window_id)
                .unwrap()
                .iter()
                .find(|node| node.name.as_deref() == Some(name))
                .map(|node| node.bounds.y())
        };
        let first_height = toast_height(&DefaultTheme::default(), false);
        assert_eq!(
            status_top(&runtime, "Second"),
            Some(16.0 + first_height + 8.0)
        );

        center.dismiss(first);
        runtime.tick(1.0);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        runtime.render(window_id).unwrap();
        // Semantics move at once; the painted toast glides.
        assert_eq!(status_top(&runtime, "Second"), Some(16.0));
        assert!(
            runtime.next_wakeup_time(window_id).unwrap().is_some(),
            "the toasts are still moving"
        );
    }

    #[test]
    fn inline_host_stacks_pinned_notifications_in_flow() {
        let center = NotificationCenter::new();
        let first =
            center.push(TransientNotification::new("First", "Has a message").duration(0.05));
        center.push(TransientNotification::new("Second", ""));
        let mut runtime = Application::new()
            .window(
                WindowBuilder::new().root(
                    crate::Stack::vertical()
                        .gap(8.0)
                        .alignment(sui_layout::Alignment::Start)
                        .with_child(
                            NotificationHost::new(center.clone())
                                .width(300.0)
                                .show_inline(),
                        )
                        .with_child(crate::Label::new("After notifications")),
                ),
            )
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        runtime
            .handle_event(
                window_id,
                Event::Window(sui_core::WindowEvent::Resized(Size::new(400.0, 400.0))),
            )
            .unwrap();
        runtime.render(window_id).unwrap();
        let bounds = |runtime: &Runtime, name: &str| {
            runtime
                .semantics(window_id)
                .unwrap()
                .iter()
                .find(|node| node.name.as_deref() == Some(name))
                .map(|node| node.bounds)
        };
        // No window margin: the stack starts at the host's own origin and the
        // host is as tall as the stack.
        let theme = DefaultTheme::default();
        let (first_height, second_height) =
            (toast_height(&theme, true), toast_height(&theme, false));
        assert_eq!(
            bounds(&runtime, "First"),
            Some(Rect::new(0.0, 0.0, 300.0, first_height))
        );
        assert_eq!(
            bounds(&runtime, "Second"),
            Some(Rect::new(0.0, first_height + 8.0, 300.0, second_height))
        );
        assert_eq!(
            bounds(&runtime, "After notifications").map(|after| after.y()),
            Some(first_height + 8.0 + second_height + 8.0)
        );
        assert!(
            runtime
                .overlay_snapshot(window_id)
                .unwrap()
                .overlays
                .is_empty(),
            "inline notifications stay out of the overlay stack"
        );

        // Pinned: nothing expires and nothing is scheduled.
        runtime.tick(1.0);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        runtime.render(window_id).unwrap();
        assert!(bounds(&runtime, "First").is_some());
        assert_eq!(runtime.next_wakeup_time(window_id).unwrap(), None);

        // Dismissal reflows at once.
        center.dismiss(first);
        runtime.render(window_id).unwrap();
        assert_eq!(bounds(&runtime, "First"), None);
        assert_eq!(
            bounds(&runtime, "Second"),
            Some(Rect::new(0.0, 0.0, 300.0, second_height))
        );
        assert_eq!(runtime.next_wakeup_time(window_id).unwrap(), None);
    }

    #[test]
    fn tone_shows_as_a_leading_dot_or_colors_the_icon() {
        use sui_scene::{Brush, SceneCommand};

        let theme = DefaultTheme::default();
        let center = NotificationCenter::new();
        center.push(TransientNotification::new("Plain", ""));
        center.push(TransientNotification::new("Failed", "").tone(SemanticTone::Danger));
        center.push(
            TransientNotification::new("Saved", "")
                .tone(SemanticTone::Success)
                .icon(IconGlyph::Check),
        );
        let mut runtime = Application::new()
            .window(
                WindowBuilder::new().root(
                    NotificationHost::new(center)
                        .theme(theme)
                        .width(300.0)
                        .show_inline(),
                ),
            )
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id).unwrap();
        let painted_in = |color: Color| {
            let mut bounds = Vec::new();
            output.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::FillPath { path, brush }
                | SceneCommand::StrokePath { path, brush, .. } = command
                    && *brush == Brush::Solid(color)
                {
                    bounds.push(path.bounds());
                }
            });
            bounds
        };

        // Toasts are 8 apart. Each leading mark is centered on its title's
        // line, which starts 10 below the toast's top.
        let line = theme.body_text_style().line_height;
        let pitch = toast_height(&theme, false) + 8.0;
        let dots = painted_in(theme.semantic_tone_color(SemanticTone::Danger));
        assert_eq!(
            dots,
            vec![Rect::new(12.0, pitch + 10.0 + (line - 8.0) * 0.5, 8.0, 8.0)],
            "the danger notification leads with one tone dot"
        );
        let icon = painted_in(theme.semantic_tone_color(SemanticTone::Success));
        assert_eq!(
            icon.len(),
            1,
            "the icon is drawn in the tone's color and replaces the dot"
        );
        let slot = Rect::new(12.0, pitch * 2.0 + 10.0 + (line - 16.0) * 0.5, 16.0, 16.0);
        assert!(
            slot.inflate(1.0, 1.0).contains(icon[0].origin)
                && icon[0].max_x() <= slot.max_x() + 1.0
                && icon[0].max_y() <= slot.max_y() + 1.0,
            "the icon stays in its slot: {:?}",
            icon[0]
        );
        assert!(
            icon[0].width() > 8.0,
            "the check mark is larger than a tone dot: {:?}",
            icon[0]
        );
    }

    #[test]
    fn toasts_fit_their_text_with_the_same_space_above_and_below() {
        use sui_scene::SceneCommand;

        // The same padding holds at every text size.
        for theme in [
            DefaultTheme::default(),
            DefaultTheme::default().with_size(crate::ControlSize::Small),
            DefaultTheme::touch(),
        ] {
            let center = NotificationCenter::new();
            center.push(TransientNotification::new("Title only", ""));
            center.push(TransientNotification::new("Titled", "With a message"));
            let mut runtime = Application::new()
                .window(
                    WindowBuilder::new().root(
                        NotificationHost::new(center)
                            .theme(theme)
                            .width(300.0)
                            .show_inline(),
                    ),
                )
                .build()
                .unwrap();
            let window_id = runtime.window_ids()[0];
            let output = runtime.render(window_id).unwrap();
            let frame = |title: &str| {
                output
                    .semantics
                    .iter()
                    .find(|node| node.name.as_deref() == Some(title))
                    .map(|node| node.bounds)
                    .unwrap_or_else(|| panic!("{title} has a status node"))
            };
            let text_top = |text: &str| {
                let mut top = None;
                output
                    .frame
                    .scene
                    .visit_commands(&mut |command| match command {
                        SceneCommand::DrawText(run) if run.text == text => {
                            top = Some(run.rect.y());
                        }
                        SceneCommand::DrawShapedText(run)
                            if run
                                .resolve(output.frame.text_layout_registry.as_ref())
                                .is_some_and(|layout| layout.text() == text) =>
                        {
                            top = Some(run.origin.y);
                        }
                        _ => {}
                    });
                top.unwrap_or_else(|| panic!("{text} is painted"))
            };
            let line = theme.body_text_style().line_height;

            let title_only = frame("Title only");
            assert_eq!(title_only.height(), 10.0 + line + 10.0);
            assert_eq!(text_top("Title only"), title_only.y() + 10.0);

            let titled = frame("Titled");
            assert_eq!(titled.height(), 10.0 + line + 4.0 + line + 10.0);
            assert_eq!(text_top("Titled"), titled.y() + 10.0);
            let message_top = text_top("With a message");
            assert_eq!(message_top, titled.y() + 10.0 + line + 4.0);
            assert_eq!(titled.max_y() - (message_top + line), 10.0);
        }
    }

    #[test]
    fn notification_center_accepts_threaded_producers() {
        let center = NotificationCenter::new();
        let producer = center.clone();
        std::thread::spawn(move || {
            producer.notify("Background task", "Indexed 42 files");
        })
        .join()
        .unwrap();

        let notifications = center.snapshot();
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0].title, "Background task");
    }
}

#[cfg(test)]
mod theme_scope_tests {
    use super::{NotificationCenter, NotificationHost, TransientNotification};
    use crate::{IconGlyph, SemanticTone, theme_scope_testing::assert_follows_theme_scope};

    fn center() -> NotificationCenter {
        let center = NotificationCenter::new();
        center.push(TransientNotification::new(
            "Saved",
            "All changes are on disk",
        ));
        center.push(TransientNotification::new("Failed", "").tone(SemanticTone::Danger));
        center.push(
            TransientNotification::new("Synced", "")
                .tone(SemanticTone::Success)
                .icon(IconGlyph::Check),
        );
        center
    }

    #[test]
    fn notification_hosts_take_the_theme_of_their_scope() {
        // In flow, so the toasts paint in the first frame instead of
        // fading in.
        assert_follows_theme_scope(
            || NotificationHost::new(center()).width(300.0).show_inline(),
            NotificationHost::theme,
        );
    }
}
