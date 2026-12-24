//! The views of a window and the answers a tree gives, on a small made-up window.

use cua_desktop::{Element, FieldAccess, Point, Rect, Role, Scroll, ScrollWith, State, Tree, View};

struct Builder(Vec<Element>, Vec<usize>);

impl Builder {
    /// Add an element at a depth. The frame is x, y, width, height.
    fn add(mut self, depth: usize, role: Role, name: &str, actions: &[&str], frame: [f64; 4]) -> Self {
        self.1.truncate(depth);
        let index = self.0.len();
        if let Some(&parent) = self.1.last() {
            self.0[parent].children.push(index);
        }
        let [x, y, width, height] = frame;
        self.0.push(Element {
            role,
            name: name.into(),
            states: [State::Sensitive].into_iter().collect(),
            actions: actions.iter().map(|&action| action.into()).collect(),
            frame: Some(Rect { x, y, width, height }),
            parent: self.1.last().copied(),
            ..Element::default()
        });
        self.1.push(index);
        self
    }

    fn with(mut self, change: impl FnMut(&mut Element)) -> Self {
        self.0.last_mut().into_iter().for_each(change);
        self
    }

    fn tree(self) -> Tree {
        Tree::new(self.0)
    }
}

fn window() -> Tree {
    Builder(vec![], vec![])
        .add(0, Role::Frame, "Report", &["doDefault", "showContextMenu"], [0., 0., 600., 400.])
        .add(1, Role::Panel, "", &["doDefault", "showContextMenu"], [0., 0., 600., 400.])
        .add(2, Role::Button, "Save", &["press", "showContextMenu"], [0., 0., 90., 30.])
        .add(3, Role::Static, "Save", &["clickAncestor"], [5., 5., 40., 20.])
        .add(2, Role::Image, "", &[], [0., 0., 0., 0.])
        .add(2, Role::ComboBox, "Plan", &["open"], [0., 40., 90., 30.])
        .with(|combo| combo.states = [State::Sensitive, State::Collapsed].into_iter().collect())
        .add(2, Role::Section, "", &["click", "showContextMenu"], [0., 80., 90., 30.])
        .add(3, Role::Static, "Open", &["clickAncestor"], [0., 80., 40., 30.])
        .add(3, Role::Static, "card", &["clickAncestor"], [40., 80., 40., 30.])
        .add(2, Role::Slider, "Volume", &["click", "decrement", "increment"], [0., 120., 90., 30.])
        .with(|slider| slider.value = Some("40".into()))
        .add(2, Role::ScrollPane, "", &[], [0., 160., 600., 100.])
        .add(3, Role::List, "", &[], [0., 160., 600., 900.])
        .add(4, Role::ListItem, "", &[], [0., 160., 600., 40.])
        .with(|item| item.states = [State::Selected].into_iter().collect())
        .add(5, Role::Label, "Row 1", &[], [0., 160., 600., 40.])
        .add(4, Role::ListItem, "", &[], [0., 600., 600., 40.])
        .add(5, Role::Label, "Row 2", &[], [0., 600., 600., 40.])
        .add(3, Role::ScrollBar, "", &[], [590., 160., 10., 100.])
        .with(|bar| bar.value = Some("12".into()))
        .tree()
}

#[test]
fn the_full_view_leaves_out_wrappers_implied_actions_and_repeated_text() {
    let expected = "\
0 frame Report
  2 button Save
  4 image
  5 combo box Plan (collapsed)
  6 section: Open card
  9 slider Volume Value: 40, Secondary Actions: decrement, increment
  11 list
    12 list item: Row 1 (selected)
    14 list item: Row 2
  16 scroll bar Value: 12";
    assert_eq!(window().render(View::Full), expected);
}

#[test]
fn the_controls_view_keeps_what_can_be_operated() {
    let expected = "\
2 button Save
5 combo box Plan (collapsed)
6 section: Open card
9 slider Volume Value: 40, Secondary Actions: decrement, increment";
    assert_eq!(window().render(View::Controls), expected);
}

#[test]
fn a_disabled_control_says_so() {
    let tree = Builder(vec![], vec![])
        .add(0, Role::Button, "Send", &["press"], [0.; 4])
        .with(|button| button.states = [].into_iter().collect())
        .tree();
    assert_eq!(tree.render(View::Full), "0 button Send (disabled)");
}

#[test]
fn a_point_is_the_middle_of_what_shows() {
    let tree = window();
    assert_eq!(tree.visible_center(2, 1.0), Some(Point { x: 45., y: 15. }));
    assert_eq!(tree.visible_center(11, 1.0), Some(Point { x: 300., y: 210. }));
    assert_eq!(tree.visible_center(14, 1.0), None, "scrolled out of its pane");
    assert_eq!(tree.visible_center(99, 1.0), None, "no such element");
}

#[test]
fn web_content_is_in_screen_pixels() {
    let web = Builder(vec![], vec![])
        .add(0, Role::Frame, "Page", &[], [0., 0., 600., 400.])
        .add(1, Role::DocumentWeb, "Page", &[], [0., 0., 1200., 800.])
        .add(2, Role::Button, "Go", &[], [100., 700., 100., 40.])
        .tree();
    assert_eq!(web.visible_center(2, 2.0), Some(Point { x: 75., y: 360. }));
}

#[test]
fn scrolling_uses_an_action_or_the_bar_of_the_pane() {
    assert_eq!(window().scroll_with(13, Scroll::Down), Some(ScrollWith::Bar { index: 16, value: 12., page: 100. }));
    assert_eq!(window().scroll_with(13, Scroll::Left), None);
    let chromium = Builder(vec![], vec![]).add(0, Role::Frame, "", &["scrollDown"], [0.; 4]).add(1, Role::Link, "", &[], [0.; 4]).tree();
    assert_eq!(chromium.scroll_with(1, Scroll::Down), Some(ScrollWith::Action { index: 0, action: "scrollDown" }));
}

#[test]
fn a_field_is_focused_in_chromium_and_filled_in_gtk() {
    let field = |root: &[&str], role: Role| {
        Builder(vec![], vec![]).add(0, Role::Frame, "", root, [0.; 4]).add(1, role, "", &["activate"], [0.; 4]).tree().field_access(1)
    };
    assert_eq!(field(&["showContextMenu"], Role::Entry), Some(FieldAccess::Focus));
    assert_eq!(field(&[], Role::Entry), Some(FieldAccess::Value));
    assert_eq!(field(&[], Role::Button), None);
}
