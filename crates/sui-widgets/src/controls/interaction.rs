use super::{set_hover_animation_target, set_press_animation_target};
use crate::{AnimationSpec, DefaultTheme, Progress};
use sui_core::{Event, KeyState, PointerButton, PointerEventKind, PointerKind, Rect};
use sui_runtime::{AnimateCtx, EventCtx, FrameClock};

/// A control typically has several independent transitions, most of which
/// never start. Keep a scalar inline until the first timed transition and
/// reuse the same progress object on subsequent events and retargets.
pub(super) enum AnimatedScalar {
    Still(f32),
    Animated(Box<Progress>),
}

impl AnimatedScalar {
    pub(super) const fn new(value: f32) -> Self {
        Self::Still(value)
    }

    pub(super) fn get(&self, clock: &impl FrameClock) -> f32 {
        match self {
            Self::Still(value) => *value,
            Self::Animated(progress) => progress.get(clock),
        }
    }

    pub(super) fn target(&self) -> f32 {
        match self {
            Self::Still(value) => *value,
            Self::Animated(progress) => progress.target(),
        }
    }

    pub(super) fn jump_to(&mut self, value: f32) {
        *self = Self::Still(value.clamp(0.0, 1.0));
    }

    pub(super) fn animate(&mut self, target: f32, spec: AnimationSpec, ctx: &mut impl AnimateCtx) {
        match self {
            Self::Still(value) => {
                let mut progress = Progress::new(*value);
                // Even an instant transition must notify the runtime.
                if progress.animate(target, spec, ctx) {
                    *self = Self::Animated(Box::new(progress));
                } else {
                    *value = progress.target();
                }
            }
            Self::Animated(progress) => {
                progress.animate(target, spec, ctx);
            }
        }
    }
}

/// Pins the interaction visuals of a control.
///
/// Widget galleries, documentation, and screenshot tests use a preview to show
/// hover, press, and focus chrome side by side without synthesizing input.
/// The preview only affects paint: the control stays interactive, keeps its
/// real semantics state, and live interaction can still add to the pinned
/// visuals. Disabled controls ignore previews, like they ignore input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InteractionPreview {
    /// Show only live interaction. This is the default.
    #[default]
    None,
    /// Paint as if a pointer rests over the control.
    Hovered,
    /// Paint as if the control is held down; implies hover.
    Pressed,
    /// Paint the keyboard focus chrome.
    Focused,
}

impl InteractionPreview {
    /// Hover progress pinned by this preview.
    pub(crate) fn hover(self) -> f32 {
        matches!(self, Self::Hovered | Self::Pressed) as u8 as f32
    }

    /// Press progress pinned by this preview.
    pub(crate) fn press(self) -> f32 {
        (self == Self::Pressed) as u8 as f32
    }

    /// Focus progress pinned by this preview.
    pub(crate) fn focus(self) -> f32 {
        (self == Self::Focused) as u8 as f32
    }

    /// Whether the preview shows the control as focused.
    pub(crate) fn is_focused(self) -> bool {
        self == Self::Focused
    }
}

/// Pointer/keyboard press state shared by ordinary and icon buttons.
pub(super) struct PressInteraction {
    pub(super) hovered: bool,
    pub(super) pressed: bool,
    hover_animation: AnimatedScalar,
    press_animation: AnimatedScalar,
    pub(super) preview: InteractionPreview,
    /// Whether a pointer press focuses the control, or leaves focus where it
    /// is.
    pub(super) focus_on_press: bool,
    /// Where the control was when a touch pressed it. The press is judged
    /// against that until it ends, so a relayout during the press, such as a
    /// soft keyboard closing, can't move the control from under a finger
    /// that stayed put.
    touch_press_bounds: Option<Rect>,
}

impl Default for PressInteraction {
    fn default() -> Self {
        Self {
            hovered: false,
            pressed: false,
            hover_animation: AnimatedScalar::new(0.0),
            press_animation: AnimatedScalar::new(0.0),
            preview: InteractionPreview::None,
            focus_on_press: true,
            touch_press_bounds: None,
        }
    }
}

impl PressInteraction {
    /// Hover progress at `clock`'s frame, including any pinned preview.
    pub(super) fn hover_progress(&self, clock: &impl FrameClock) -> f32 {
        self.hover_animation.get(clock).max(self.preview.hover())
    }

    /// Press progress at `clock`'s frame, including any pinned preview.
    pub(super) fn press_progress(&self, clock: &impl FrameClock) -> f32 {
        self.press_animation.get(clock).max(self.preview.press())
    }

    pub(super) fn event(
        &mut self,
        ctx: &mut EventCtx,
        event: &Event,
        enabled: bool,
        theme: impl Fn() -> DefaultTheme,
    ) -> bool {
        if !enabled {
            if self.hovered || self.pressed {
                let theme = theme();
                self.hovered = false;
                self.pressed = false;
                self.touch_press_bounds = None;
                set_hover_animation_target(&mut self.hover_animation, 0.0, &theme, ctx);
                set_press_animation_target(&mut self.press_animation, 0.0, &theme, ctx);
                ctx.request_paint();
                ctx.request_semantics();
            }
            return false;
        }

        match event {
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Move => {
                let bounds = self.touch_press_bounds.unwrap_or(ctx.bounds());
                self.set_hovered(bounds.contains(pointer.position), ctx, &theme);
            }
            Event::Pointer(_pointer) if matches!(_pointer.kind, PointerEventKind::Enter) => {
                self.set_hovered(true, ctx, &theme);
            }
            Event::Pointer(_pointer) if matches!(_pointer.kind, PointerEventKind::Leave) => {
                self.set_hovered(false, ctx, &theme);
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary) =>
            {
                let theme = theme();
                self.pressed = true;
                self.hovered = true;
                self.touch_press_bounds =
                    (pointer.pointer_kind == PointerKind::Touch).then(|| ctx.bounds());
                set_hover_animation_target(&mut self.hover_animation, 1.0, &theme, ctx);
                set_press_animation_target(&mut self.press_animation, 1.0, &theme, ctx);
                ctx.request_pointer_capture(pointer.pointer_id);
                if self.focus_on_press {
                    ctx.request_focus();
                } else {
                    ctx.keep_focus();
                }
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && (pointer.button == Some(PointerButton::Primary) || self.pressed) =>
            {
                let theme = theme();
                let bounds = self.touch_press_bounds.take().unwrap_or(ctx.bounds());
                let hovered = bounds.contains(pointer.position);
                let activate = self.pressed && hovered;
                self.pressed = false;
                self.hovered = hovered;
                set_hover_animation_target(
                    &mut self.hover_animation,
                    hovered as u8 as f32,
                    &theme,
                    ctx,
                );
                set_press_animation_target(&mut self.press_animation, 0.0, &theme, ctx);
                ctx.release_pointer_capture(pointer.pointer_id);
                if activate {
                    return true;
                }
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel => {
                if self.pressed {
                    let theme = theme();
                    self.pressed = false;
                    self.hovered = false;
                    self.touch_press_bounds = None;
                    set_hover_animation_target(&mut self.hover_animation, 0.0, &theme, ctx);
                    set_press_animation_target(&mut self.press_animation, 0.0, &theme, ctx);
                    ctx.release_pointer_capture(pointer.pointer_id);
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
            }
            Event::Keyboard(key)
                if key.state == KeyState::Pressed
                    && ctx.is_focused()
                    && matches!(key.key.as_str(), "Enter" | " ") =>
            {
                return true;
            }
            _ => {}
        }

        false
    }

    fn set_hovered(
        &mut self,
        hovered: bool,
        ctx: &mut EventCtx,
        theme: &impl Fn() -> DefaultTheme,
    ) {
        if self.hovered != hovered {
            let theme = theme();
            self.hovered = hovered;
            set_hover_animation_target(
                &mut self.hover_animation,
                hovered as u8 as f32,
                &theme,
                ctx,
            );
            ctx.request_paint();
            ctx.request_semantics();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Easing, Interpolate};
    use sui_runtime::Motion;

    struct Clock(f64);

    impl FrameClock for Clock {
        fn frame_time(&self) -> f64 {
            self.0
        }
    }

    impl AnimateCtx for Clock {
        fn animate_after<T: Interpolate + Copy + PartialEq>(
            &mut self,
            motion: &mut Motion<T>,
            target: T,
            delay: f64,
            spec: AnimationSpec,
        ) -> bool {
            motion.start_after(target, self.0, delay, spec).is_some()
        }
    }

    #[test]
    fn idle_controls_keep_progress_inline_and_retarget_like_live_progress() {
        let mut clock = Clock(0.0);
        let tween = AnimationSpec::tween(0.2, Easing::EaseInOut);
        let mut scalar = AnimatedScalar::new(0.0);
        scalar.animate(0.0, tween, &mut clock);
        scalar.animate(1.0, AnimationSpec::INSTANT, &mut clock);
        assert!(matches!(scalar, AnimatedScalar::Still(1.0)));

        let mut reference = Progress::new(1.0);
        for (at, target) in [(0.0, 0.0), (0.1, 1.0), (0.16, 0.0)] {
            clock.0 = at;
            scalar.animate(target, tween, &mut clock);
            reference.animate(target, tween, &mut clock);
            assert_eq!(scalar.target(), reference.target());
            for dt in [0.0, 0.01, 0.08, 0.2] {
                assert_eq!(scalar.get(&(at + dt)), reference.at(at + dt));
            }
        }
        scalar.jump_to(2.0);
        assert!(matches!(scalar, AnimatedScalar::Still(1.0)));
    }
}
