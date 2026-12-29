use gpui::actions;
actions!(review_tree, [Up, Down, Left, Right, Home, End, Open]);
pub(in crate::kagan) const CONTEXT: &str = "ReviewTree";
#[derive(Clone, Copy)]
pub(super) enum TreeKey {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Open,
}
mod view;
