//! A widget property that is fixed, read when needed, or observed, as the
//! `p`, `p_when`, and `p_from` builders set it.

use std::any::Any;

use sui_reactive::{Observable, Signal};

/// Reader properties do not notify a widget when their value changes.
/// Mark the output only when a callback actually consults such a property.
pub(crate) fn untracked<T>(read: impl Fn() -> T + 'static) -> impl Fn() -> T + 'static {
    move || {
        sui_runtime::mark_output_untracked();
        read()
    }
}

pub(crate) fn reader<T>(read: impl Fn() -> T + 'static) -> Box<dyn Fn() -> T> {
    Box::new(untracked(read))
}

pub(crate) enum Binding<T> {
    Fixed(T),
    Reader(Box<dyn Fn() -> T>),
    Signal(Signal<T>),
    Source(Box<dyn Observable<T>>),
}

impl<T: Clone + 'static> Binding<T> {
    pub(crate) fn new(value: T) -> Self {
        Self::Fixed(value)
    }

    /// Fix the value, dropping any reader or observable.
    pub(crate) fn set(&mut self, value: T) {
        *self = Self::Fixed(value);
    }

    /// Read the value from `reader` whenever it is needed.
    pub(crate) fn set_when(&mut self, read: impl Fn() -> T + 'static) {
        *self = Self::Reader(reader(read));
    }

    /// Follow `source`, which the widget subscribes to through [`Self::observe`].
    pub(crate) fn set_from(&mut self, source: impl Observable<T> + 'static) {
        // A signal already shares its value and subscription registry.
        *self = match (&source as &dyn Any).downcast_ref::<Signal<T>>() {
            Some(signal) => Self::Signal(signal.clone()),
            None => Self::Source(Box::new(source)),
        };
    }

    pub(crate) fn get(&self) -> T {
        match self {
            Self::Fixed(value) => value.clone(),
            Self::Reader(read) => read(),
            Self::Signal(signal) => signal.get(),
            Self::Source(source) => source.get(),
        }
    }

    /// Subscribe through `observe`, such as a context's `observe`, when the
    /// value is observed, so the widget repaints when it changes.
    pub(crate) fn observe(&self, observe: impl FnOnce(&dyn Observable<T>)) {
        match self {
            Self::Signal(signal) => observe(signal),
            Self::Source(source) => observe(source.as_ref()),
            Self::Reader(_) | Self::Fixed(_) => {}
        }
    }

    /// Whether the value can change without the widget being told, which
    /// rules out reusing the widget's last output.
    pub(crate) fn is_live(&self) -> bool {
        !matches!(self, Self::Fixed(_))
    }

    /// The current value when it is read or observed, and `None` when it is
    /// fixed, for widgets that keep the applied value in their own state.
    pub(crate) fn live(&self) -> Option<T> {
        self.is_live().then(|| self.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn switching_sources_releases_readers_and_only_observes_the_active_source() {
        let mut value = Binding::new("fixed".to_owned());
        assert_eq!(value.live(), None);
        let reader = Arc::new("read".to_owned());
        let weak = Arc::downgrade(&reader);
        value.set_when(move || (*reader).clone());
        assert_eq!(value.live().as_deref(), Some("read"));
        let source = Signal::new("observed".to_owned());
        value.set_from(source.clone());
        assert!(matches!(value, Binding::Signal(_)));
        assert!(weak.upgrade().is_none());
        let mut seen = None;
        value.observe(|input| seen = Some(input.get()));
        assert_eq!(seen.as_deref(), Some("observed"));
        value.set_from(source.select(|text| text.to_uppercase()));
        assert_eq!(value.get(), "OBSERVED");
        value.observe(|input| seen = Some(input.get()));
        assert_eq!(seen.as_deref(), Some("OBSERVED"));
        value.set("final".to_owned());
        source.set("next".to_owned());
        value.observe(|_| panic!("fixed binding still observes its old source"));
        assert_eq!(value.live(), None);
        assert_eq!(value.get(), "final");
    }
}
