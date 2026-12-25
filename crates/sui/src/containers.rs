pub use sui_widgets::ShaderEffect;
pub use sui_widgets::containers::*;
pub use sui_widgets::panes::*;

/// Build a horizontal [`Flex`] from child widgets in source order.
/// The result supports the usual flex builders, such as [`Flex::gap`].
#[macro_export]
macro_rules! row {
    ($($child:expr),* $(,)?) => {
        $crate::Flex::horizontal()$(.with_child($child))*
    };
}

/// Build a vertical [`Flex`] from child widgets in source order.
/// Use `sui::column![...]` or explicitly `use sui::column` to distinguish
/// this layout helper from Rust's built-in `column!()` source-location macro.
#[macro_export]
macro_rules! column {
    ($($child:expr),* $(,)?) => {
        $crate::Flex::vertical()$(.with_child($child))*
    };
}

#[cfg(test)]
mod tests {
    use crate::{Axis, Button, Label};

    #[test]
    fn layout_macros_build_flex_children_once_in_order() {
        let mut order = Vec::new();
        let mut label = |text| {
            order.push(text);
            Label::new(text)
        };
        let content = column![
            row![label("first"), Button::new("Action"), label("last"),].gap(4.0),
            row![],
        ];
        assert_eq!(order, ["first", "last"]);
        assert_eq!(content.style().axis, Axis::Vertical);
        assert_eq!(content.children().len(), 2);
        assert_eq!(row![].style().axis, Axis::Horizontal);
        assert!(column![].children().is_empty());
    }
}
