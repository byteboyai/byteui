//! `TabBar` 的 `Widget` 实现:布局、事件翻译、绘制。状态转移在 [`super::state`]。

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

use iced_widget::core::widget::{Operation, Tree, tree};
use iced_widget::core::{
    Clipboard, Element, Event, Font, Layout, Length, Point, Rectangle, Shell, Size, Vector, Widget,
    layout, mouse, overlay, renderer, text as core_text, window,
};
use iced_widget::{Space, container, text};

use super::TabBarEvent;
use super::state::State;
use crate::feedback::tooltip::controlled_tooltip;
use crate::interaction::panel_tabs::{
    PANEL_TAB_PAD_LEFT, PANEL_TAB_PAD_X, PANEL_TAB_PAD_Y, close_color, combined_hover,
    tab_container_style, title_color,
};
use crate::interaction::tab_strip::{tab_window, tab_window_reveal};
use crate::theme::font::top_bar_font;

/// 页签之间的间距。
const TAB_GAP: f32 = 4.0;
/// 标题、后缀、× 之间的间距。
const SLOT_GAP: f32 = 2.0;
/// 前缀与标题之间的间距。
const PREFIX_GAP: f32 = 4.0;
/// 淡入动画的帧间隔。
const FRAME: Duration = Duration::from_millis(16);
/// 每个页签固定占 4 个子控件槽。
const SLOTS: usize = 4;
const TITLE: usize = 0;
const PREFIX: usize = 1;
const SUFFIX: usize = 2;
const CLOSE: usize = 3;
/// 画的顺序(从左到右)。
const VISUAL: [usize; SLOTS] = [PREFIX, TITLE, SUFFIX, CLOSE];

type El<'a, M, R> = Element<'a, M, iced_widget::Theme, R>;

pub struct Tab<'a, Id, M, R = iced_renderer::Renderer> {
    /// 跨整个应用唯一且稳定:控件按它认页签。
    pub id: Id,
    pub title: String,
    pub prefix: Option<El<'a, M, R>>,
    pub suffix: Option<El<'a, M, R>>,
    pub closable: bool,
}

struct Meta<Id> {
    id: Id,
    closable: bool,
    has_prefix: bool,
    has_suffix: bool,
}

pub struct TabBar<'a, Id, M, F, R = iced_renderer::Renderer>
where
    F: Fn(TabBarEvent<Id>) -> M,
{
    tabs: Vec<Meta<Id>>,
    children: Vec<El<'a, M, R>>,
    active: Option<Id>,
    on_event: F,
    epoch: u64,
}

impl<'a, Id, M, F, R> TabBar<'a, Id, M, F, R>
where
    Id: Clone + Eq + Hash + 'static,
    M: Clone + 'a,
    F: Fn(TabBarEvent<Id>) -> M,
    R: core_text::Renderer<Font = Font> + 'a,
{
    pub fn new(tabs: Vec<Tab<'a, Id, M, R>>, active: Option<Id>, on_event: F) -> Self {
        let close_size = crate::theme::geometry::tab_button_size();
        let mut meta = Vec::with_capacity(tabs.len());
        let mut children = Vec::with_capacity(tabs.len() * SLOTS);
        for tab in tabs {
            meta.push(Meta {
                id: tab.id,
                closable: tab.closable,
                has_prefix: tab.prefix.is_some(),
                has_suffix: tab.suffix.is_some(),
            });
            // 标题与 × 不设颜色:绘制时经 `renderer::Style::text_color` 传入,
            // 这样悬停颜色可以在画的那一刻才决定。
            let title: El<'a, M, R> = container(
                text(tab.title.clone())
                    .font(top_bar_font())
                    .size(crate::theme::font::body())
                    .wrapping(core_text::Wrapping::None),
            )
            .into();
            children.push(controlled_tooltip(
                title,
                tab.title,
                iced_widget::tooltip::Position::Top,
                false,
            ));
            children.push(tab.prefix.unwrap_or_else(|| Space::new().into()));
            children.push(tab.suffix.unwrap_or_else(|| Space::new().into()));
            children.push(
                container(text("×").size(crate::theme::font::body()))
                    .center_x(Length::Fixed(close_size))
                    .center_y(Length::Fixed(close_size))
                    .into(),
            );
        }
        Self {
            tabs: meta,
            children,
            active,
            on_event,
            epoch: 0,
        }
    }

    /// 宿主在别处(如原生网页视图上)收到松手时递增,控件据此结束拖拽。
    pub fn drag_epoch(mut self, epoch: u64) -> Self {
        self.epoch = epoch;
        self
    }

    fn ids(&self) -> Vec<Id> {
        self.tabs.iter().map(|t| t.id.clone()).collect()
    }

    fn present(&self, tab: usize, slot: usize) -> bool {
        match slot {
            PREFIX => self.tabs[tab].has_prefix,
            SUFFIX => self.tabs[tab].has_suffix,
            CLOSE => self.tabs[tab].closable,
            _ => true,
        }
    }

    /// 光标下的 (页签下标, 是否在 × 上)。
    fn hit(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> Option<(usize, bool)> {
        if !cursor.is_over(layout.bounds()) {
            return None;
        }
        layout.children().enumerate().find_map(|(index, tab)| {
            (tab.bounds().width > 0.0 && cursor.is_over(tab.bounds())).then(|| {
                let on_close =
                    self.tabs[index].closable && cursor.is_over(tab.child(CLOSE).bounds());
                (index, on_close)
            })
        })
    }

    /// 在每个可见页签的每个现有子控件上跑一遍 `f`。
    fn for_visible<'l>(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'l>,
        mut f: impl FnMut(&mut El<'a, M, R>, &mut Tree, Layout<'l>),
    ) {
        for (index, tab_layout) in layout.children().enumerate() {
            if tab_layout.bounds().width <= 0.0 {
                continue;
            }
            for slot in 0..SLOTS {
                if self.present(index, slot) {
                    let at = index * SLOTS + slot;
                    f(
                        &mut self.children[at],
                        &mut tree.children[at],
                        tab_layout.child(slot),
                    );
                }
            }
        }
    }
}

/// 所有节点都是零尺寸的页签(窗口外)。
fn hidden_node() -> layout::Node {
    layout::Node::with_children(
        Size::ZERO,
        (0..SLOTS).map(|_| layout::Node::new(Size::ZERO)).collect(),
    )
}

impl<'a, Id, M, F, R> Widget<M, iced_widget::Theme, R> for TabBar<'a, Id, M, F, R>
where
    Id: Clone + Eq + Hash + 'static,
    M: Clone + 'a,
    F: Fn(TabBarEvent<Id>) -> M,
    R: core_text::Renderer<Font = Font> + 'a,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Id>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Id>::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    /// 子树按页签 ID 重排,而不是按位置:换位、关闭后提示和后缀的内部状态跟着页签走。
    fn diff(&self, tree: &mut Tree) {
        let ids = self.ids();
        let state = tree.state.downcast_mut::<State<Id>>();
        let mut old = std::mem::take(&mut tree.children).into_iter();
        let mut by_id: HashMap<Id, Vec<Tree>> = std::mem::take(&mut state.tree_ids)
            .into_iter()
            .map(|id| (id, old.by_ref().take(SLOTS).collect()))
            .collect();
        for (index, id) in ids.iter().enumerate() {
            let widgets = &self.children[index * SLOTS..(index + 1) * SLOTS];
            match by_id.remove(id) {
                Some(mut subtrees) if subtrees.len() == SLOTS => {
                    for (subtree, widget) in subtrees.iter_mut().zip(widgets) {
                        subtree.diff(widget);
                    }
                    tree.children.append(&mut subtrees);
                }
                _ => tree.children.extend(widgets.iter().map(Tree::new)),
            }
        }
        state.retain(&ids);
        state.tree_ids = ids;
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let available = limits.max().width;
        let unbounded =
            layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, limits.max().height));

        let mut measured = Vec::with_capacity(self.tabs.len());
        for index in 0..self.tabs.len() {
            let nodes: Vec<layout::Node> = (0..SLOTS)
                .map(|slot| {
                    let at = index * SLOTS + slot;
                    if self.present(index, slot) {
                        self.children[at].as_widget_mut().layout(
                            &mut tree.children[at],
                            renderer,
                            &unbounded,
                        )
                    } else {
                        layout::Node::new(Size::ZERO)
                    }
                })
                .collect();
            let mut width = PANEL_TAB_PAD_LEFT + PANEL_TAB_PAD_X;
            let mut height = 0.0_f32;
            let mut previous = None;
            for slot in VISUAL {
                if !self.present(index, slot) {
                    continue;
                }
                width += nodes[slot].size().width + gap_after(previous);
                height = height.max(nodes[slot].size().height);
                previous = Some(slot);
            }
            measured.push((nodes, width, height + 2.0 * PANEL_TAB_PAD_Y));
        }

        let widths: Vec<f32> = measured.iter().map(|m| m.1).collect();
        let height = measured.iter().fold(0.0_f32, |h, m| h.max(m.2));

        let ids = self.ids();
        let state = tree.state.downcast_mut::<State<Id>>();
        // 滚动起点按 ID 记:换项目、关掉起点页签时找不到它,回到最左。
        let mut first = state
            .first
            .as_ref()
            .and_then(|id| ids.iter().position(|other| other == id))
            .unwrap_or(0);
        // 只在选中项或页签列表变化时把选中项滚入可见区,避免每帧抢滚动位置。
        if state.active != self.active || state.ids != ids {
            if let Some(target) = self
                .active
                .as_ref()
                .and_then(|active| ids.iter().position(|id| id == active))
            {
                first = tab_window_reveal(&widths, TAB_GAP, available, first, target);
            }
            state.active = self.active.clone();
            state.ids = ids.clone();
        }
        let window = tab_window(&widths, TAB_GAP, available, first);
        state.first = ids.get(window.first).cloned();

        let mut x = 0.0;
        let tabs = measured
            .into_iter()
            .enumerate()
            .map(|(index, (nodes, width, tab_height))| {
                if index < window.first || index >= window.visible_end {
                    return hidden_node();
                }
                let mut cursor_x = PANEL_TAB_PAD_LEFT;
                let mut previous = None;
                let mut placed: Vec<layout::Node> = Vec::with_capacity(SLOTS);
                let mut offsets = [0.0_f32; SLOTS];
                for slot in VISUAL {
                    if !self.present(index, slot) {
                        continue;
                    }
                    cursor_x += gap_after(previous);
                    offsets[slot] = cursor_x;
                    cursor_x += nodes[slot].size().width;
                    previous = Some(slot);
                }
                for (slot, node) in nodes.into_iter().enumerate() {
                    let y = (tab_height - node.size().height) / 2.0;
                    placed.push(node.move_to(Point::new(offsets[slot], y.max(0.0))));
                }
                let node = layout::Node::with_children(Size::new(width, tab_height), placed)
                    .move_to(Point::new(x, 0.0));
                x += width + TAB_GAP;
                node
            })
            .collect();

        let size = limits.resolve(Length::Fill, Length::Shrink, Size::new(x, height));
        layout::Node::with_children(size, tabs)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.for_visible(tree, layout, |child, state, child_layout| {
            child.as_widget_mut().update(
                state,
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        });

        let hit = self.hit(layout, cursor);
        let epoch = self.epoch;
        let state = tree.state.downcast_mut::<State<Id>>();

        // 每次调用都按当前光标重算,不靠"移入/移出"这种会漏的边沿事件。
        for (index, tab) in self.tabs.iter().enumerate() {
            let on_title = hit.is_some_and(|(i, on_close)| i == index && !on_close);
            let on_close = hit.is_some_and(|(i, on_close)| i == index && on_close);
            state.set_target(&tab.id, on_title, on_close);
        }

        if let Some(ended) = state.sync_epoch(epoch) {
            shell.publish((self.on_event)(ended));
        }
        if cursor.position().is_none() {
            state.pressed_close = None;
            if let Some(ended) = state.release() {
                shell.publish((self.on_event)(ended));
            }
        }

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                if state.advance() {
                    shell.request_redraw_at(*now + FRAME);
                }
                return;
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if !shell.is_event_captured() =>
            {
                if let (Some((index, on_close)), Some(at)) = (hit, cursor.position()) {
                    let id = self.tabs[index].id.clone();
                    if on_close {
                        state.pressed_close = Some(id);
                    } else {
                        shell.publish((self.on_event)(TabBarEvent::Select(id.clone())));
                        state.press(id, at, epoch);
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(pressed) = state.pressed_close.take()
                    && let Some((index, true)) = hit
                    && self.tabs[index].id == pressed
                {
                    shell.publish((self.on_event)(TabBarEvent::Close(pressed)));
                }
                if let Some(ended) = state.release() {
                    shell.publish((self.on_event)(ended));
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(at) = cursor.position() {
                    let over = hit.map(|(index, _)| (&self.tabs[index].id, index));
                    for event in state.drag_to(at, over) {
                        shell.publish((self.on_event)(event));
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
                if !shell.is_event_captured() =>
            {
                if let Some((index, _)) = hit {
                    let id = self.tabs[index].id.clone();
                    shell.publish((self.on_event)(TabBarEvent::ContextMenu(id)));
                    shell.capture_event();
                }
            }
            _ => {}
        }

        if state.animating() {
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &R,
    ) -> mouse::Interaction {
        if tree.state.downcast_ref::<State<Id>>().dragging() {
            return mouse::Interaction::Grabbing;
        }
        let Some((index, _)) = self.hit(layout, cursor) else {
            return mouse::Interaction::default();
        };
        let tab_layout = layout.child(index);
        if self.present(index, SUFFIX) && cursor.is_over(tab_layout.child(SUFFIX).bounds()) {
            let at = index * SLOTS + SUFFIX;
            return self.children[at].as_widget().mouse_interaction(
                &tree.children[at],
                tab_layout.child(SUFFIX),
                cursor,
                viewport,
                renderer,
            );
        }
        mouse::Interaction::Pointer
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut R,
        theme: &iced_widget::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let state = tree.state.downcast_ref::<State<Id>>();
        renderer.with_layer(clip, |renderer| {
            for (index, tab_layout) in layout.children().enumerate() {
                if tab_layout.bounds().width <= 0.0 {
                    continue;
                }
                let tab = &self.tabs[index];
                let active = self.active.as_ref() == Some(&tab.id);
                let (title_t, close_t) = state.progress(&tab.id);
                let hover = combined_hover(title_t, close_t);

                let look = tab_container_style(active, hover)(theme);
                if let Some(background) = look.background {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: tab_layout.bounds(),
                            border: look.border,
                            ..renderer::Quad::default()
                        },
                        background,
                    );
                }

                for slot in VISUAL {
                    if !self.present(index, slot) {
                        continue;
                    }
                    let text_color = match slot {
                        TITLE => title_color(active, title_t),
                        CLOSE => close_color(hover, close_t),
                        _ => style.text_color,
                    };
                    let at = index * SLOTS + slot;
                    self.children[at].as_widget().draw(
                        &tree.children[at],
                        renderer,
                        theme,
                        &renderer::Style { text_color },
                        tab_layout.child(slot),
                        cursor,
                        &clip,
                    );
                }
            }
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &R,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.for_visible(tree, layout, |child, state, child_layout| {
                child
                    .as_widget_mut()
                    .operate(state, child_layout, renderer, operation);
            });
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced_widget::Theme, R>> {
        let visible: Vec<Option<Layout<'b>>> = layout
            .children()
            .flat_map(|tab| {
                let shown = tab.bounds().width > 0.0;
                (0..SLOTS).map(move |slot| shown.then(|| tab.child(slot)))
            })
            .collect();
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(visible)
            .filter_map(|((child, state), child_layout)| {
                child
                    .as_widget_mut()
                    .overlay(state, child_layout?, renderer, viewport, translation)
            })
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

/// 前一个槽位决定与下一个之间的间距。
fn gap_after(previous: Option<usize>) -> f32 {
    match previous {
        None => 0.0,
        Some(PREFIX) => PREFIX_GAP,
        Some(_) => SLOT_GAP,
    }
}

impl<'a, Id, M, F, R> From<TabBar<'a, Id, M, F, R>> for El<'a, M, R>
where
    Id: Clone + Eq + Hash + 'static,
    M: Clone + 'a,
    F: Fn(TabBarEvent<Id>) -> M + 'a,
    R: core_text::Renderer<Font = Font> + 'a,
{
    fn from(bar: TabBar<'a, Id, M, F, R>) -> Self {
        Element::new(bar)
    }
}
