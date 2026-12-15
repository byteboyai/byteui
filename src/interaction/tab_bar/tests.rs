//! 不经 runtime,直接驱动控件的 `diff` / `layout` / `update`。`()` 渲染器量出的文字宽度
//! 为零,页签宽度只剩内边距与 ×,所以"点页签"取左侧内边距处。

use iced_widget::core::time::Instant;
use iced_widget::core::widget::Tree;
use iced_widget::core::{
    Element, Event, Layout, Point, Rectangle, Shell, Size, clipboard, layout, mouse, window,
};

use super::state::State;
use super::{Tab, TabBar, TabBarEvent};

type Ev = TabBarEvent<u32>;

struct Harness {
    ids: Vec<u32>,
    active: Option<u32>,
    width: f32,
    epoch: u64,
    tree: Tree,
    node: layout::Node,
}

impl Harness {
    fn new(ids: &[u32], active: Option<u32>, width: f32) -> Self {
        let mut h = Self {
            ids: ids.to_vec(),
            active,
            width,
            epoch: 0,
            tree: Tree::empty(),
            node: layout::Node::new(Size::ZERO),
        };
        h.relayout();
        h
    }

    fn bar(&self) -> Element<'static, Ev, iced_widget::Theme, ()> {
        let tabs = self
            .ids
            .iter()
            .map(|id| Tab {
                id: *id,
                title: format!("tab {id}"),
                prefix: None,
                suffix: None,
                closable: true,
            })
            .collect();
        TabBar::new(tabs, self.active, |event| event)
            .drag_epoch(self.epoch)
            .into()
    }

    /// 重建控件、比对控件树并重新布局,返回控件本身。
    fn rebuild(&mut self) -> Element<'static, Ev, iced_widget::Theme, ()> {
        let mut bar = self.bar();
        if self.tree.tag == bar.as_widget().tag() {
            self.tree.diff(bar.as_widget());
        } else {
            self.tree = Tree::new(bar.as_widget());
        }
        let limits = layout::Limits::new(Size::ZERO, Size::new(self.width, 100.0));
        self.node = bar.as_widget_mut().layout(&mut self.tree, &(), &limits);
        bar
    }

    fn relayout(&mut self) {
        self.rebuild();
    }

    fn update(&mut self, event: Event, cursor: mouse::Cursor) -> Vec<Ev> {
        let mut bar = self.rebuild();
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        bar.as_widget_mut().update(
            &mut self.tree,
            &event,
            Layout::new(&self.node),
            cursor,
            &(),
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(Size::new(1000.0, 1000.0)),
        );
        messages
    }

    fn send(&mut self, event: Event, at: Point) -> Vec<Ev> {
        self.update(event, mouse::Cursor::Available(at))
    }

    fn tab_bounds(&self, index: usize) -> Rectangle {
        Layout::new(&self.node).child(index).bounds()
    }

    /// 页签左侧内边距里的一点:一定不在 × 上。
    fn center_of(&self, index: usize) -> Point {
        let b = self.tab_bounds(index);
        Point::new(b.x + 3.0, b.center_y())
    }

    fn close_of(&self, index: usize) -> Point {
        Layout::new(&self.node)
            .child(index)
            .child(3)
            .bounds()
            .center()
    }

    fn redraw(&mut self, cursor: mouse::Cursor) {
        for _ in 0..30 {
            self.update(
                Event::Window(window::Event::RedrawRequested(Instant::now())),
                cursor,
            );
        }
    }

    fn settle(&mut self, at: Point) {
        self.send(moved(at), at);
        self.redraw(mouse::Cursor::Available(at));
    }

    fn settle_unavailable(&mut self) {
        self.update(
            Event::Mouse(mouse::Event::CursorLeft),
            mouse::Cursor::Unavailable,
        );
        self.redraw(mouse::Cursor::Unavailable);
    }

    fn hover(&self) -> Vec<f32> {
        let state = self.tree.state.downcast_ref::<State<u32>>();
        self.ids.iter().map(|id| state.progress(id).0).collect()
    }
}

fn left_press() -> Event {
    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
}

fn left_release() -> Event {
    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
}

fn moved(to: Point) -> Event {
    Event::Mouse(mouse::Event::CursorMoved { position: to })
}

#[test]
fn pressing_close_emits_close_only() {
    let mut h = Harness::new(&[1, 2], Some(1), 600.0);
    let at = h.close_of(1);
    let mut got = h.send(left_press(), at);
    got.extend(h.send(left_release(), at));
    assert_eq!(got, vec![TabBarEvent::Close(2)]);
}

#[test]
fn pressing_a_tab_selects_and_dragging_moves_it() {
    let mut h = Harness::new(&[1, 2], Some(1), 600.0);
    let (a, b) = (h.center_of(0), h.center_of(1));
    assert_eq!(h.send(left_press(), a), vec![TabBarEvent::Select(1)]);
    assert_eq!(
        h.send(moved(b), b),
        vec![TabBarEvent::DragStart, TabBarEvent::Move { id: 1, to: 1 }]
    );
}

#[test]
fn a_bumped_epoch_ends_the_drag() {
    let mut h = Harness::new(&[1, 2], Some(1), 600.0);
    let (a, b) = (h.center_of(0), h.center_of(1));
    h.send(left_press(), a);
    h.send(moved(b), b);
    h.epoch += 1;
    assert_eq!(h.send(moved(a), a), vec![TabBarEvent::DragEnd]);
    assert_eq!(h.send(moved(b), b), vec![]);
}

#[test]
fn a_tab_wider_than_the_bar_is_still_laid_out() {
    let h = Harness::new(&[1], Some(1), 20.0);
    assert!(h.tab_bounds(0).width > 0.0);
}

#[test]
fn only_the_tab_under_the_cursor_is_hovered() {
    let mut h = Harness::new(&[1, 2, 3], Some(2), 600.0);
    let (a, c) = (h.center_of(0), h.center_of(2));
    h.settle(a);
    h.settle(c);
    assert_eq!(h.hover(), vec![0.0, 0.0, 1.0]);
    h.settle_unavailable();
    assert_eq!(h.hover(), vec![0.0, 0.0, 0.0]);
}

#[test]
fn hover_follows_ids_when_the_list_is_replaced() {
    let mut h = Harness::new(&[1, 2], Some(1), 600.0);
    let b = h.center_of(1);
    h.settle(b);
    h.ids = vec![7, 8];
    h.active = Some(7);
    h.relayout();
    assert_eq!(h.hover(), vec![0.0, 0.0]);
}

#[test]
fn an_off_window_active_tab_is_scrolled_into_view() {
    let mut h = Harness::new(&[1, 2, 3, 4, 5, 6], Some(1), 120.0);
    assert_eq!(h.tab_bounds(5).width, 0.0);
    h.active = Some(6);
    h.relayout();
    assert!(h.tab_bounds(5).width > 0.0);
}

#[test]
fn scroll_start_does_not_carry_over_to_another_list() {
    // 先量出这个宽度能放下几个页签。
    let probe = Harness::new(&(1..=12).collect::<Vec<u32>>(), Some(1), 120.0);
    let visible = (0..12).filter(|i| probe.tab_bounds(*i).width > 0.0).count() as u32;
    assert!(visible >= 2);
    // 比可见数多一个:选中最后一个后,窗口从第 2 个页签开始。
    let first_list: Vec<u32> = (1..=visible + 1).collect();
    let mut h = Harness::new(&first_list, Some(1), 120.0);
    h.active = Some(visible + 1);
    h.relayout();
    assert_eq!(h.tab_bounds(0).width, 0.0);
    // 换成另一个项目的页签,选中项在旧窗口里也看得见。
    h.ids = (101..=100 + visible + 1).collect();
    h.active = Some(102);
    h.relayout();
    assert!(h.tab_bounds(0).width > 0.0, "新列表应从头开始显示");
}

#[test]
fn the_active_tab_stays_visible_when_the_bar_gets_narrower() {
    let ids: Vec<u32> = (1..=8).collect();
    let mut h = Harness::new(&ids, Some(8), 400.0);
    assert!(h.tab_bounds(7).width > 0.0);
    // 面板被拖窄:选中的页签没变,也必须仍然看得见。
    h.width = 90.0;
    h.relayout();
    assert!(h.tab_bounds(7).width > 0.0, "选中页签被挤出了可见区");
}
