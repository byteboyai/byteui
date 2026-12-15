//! 页签栏的纯状态转移(不含控件与布局):悬停淡入、拖拽确认、滚动起点。

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use iced_widget::core::Point;

use super::TabBarEvent;
use crate::interaction::tab_strip::tab_drag_past_threshold;

/// 单个页签的悬停进度(0..=1)与目标。
#[derive(Debug, Default, Clone, Copy)]
struct Hover {
    title: f32,
    close: f32,
    title_on: bool,
    close_on: bool,
}

impl Hover {
    fn animating(&self) -> bool {
        self.title != target(self.title_on) || self.close != target(self.close_on)
    }
}

fn target(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}

/// 每拍走剩余距离的一半,差得足够小就直接到位。
fn step(t: f32, goal: f32) -> f32 {
    let next = t + (goal - t) * 0.5;
    if (goal - next).abs() < 0.01 {
        goal
    } else {
        next
    }
}

#[derive(Debug)]
struct Drag<Id> {
    id: Id,
    pressed_at: Point,
    epoch: u64,
    confirmed: bool,
}

/// 上一次布局时影响"选中页签是否可见"的全部输入;任何一项变了才重新把选中页签滚入可见区,
/// 其余时候保留用户滚轮滚出的位置。
#[derive(Debug, PartialEq)]
pub(crate) struct LayoutKey<Id> {
    pub(crate) active: Option<Id>,
    pub(crate) ids: Vec<Id>,
    pub(crate) available: u32,
    pub(crate) widths: Vec<u32>,
}

#[derive(Debug)]
pub(crate) struct State<Id> {
    hover: HashMap<Id, Hover>,
    drag: Option<Drag<Id>>,
    /// 已确认的拖拽因页签消失而丢弃,还没告诉宿主。
    drag_lost: bool,
    /// 横向滚动的起始页签 ID;页签列表换了或它被关掉时回到最左。
    pub(crate) first: Option<Id>,
    pub(crate) layout_key: Option<LayoutKey<Id>>,
    /// 页签放不下(有页签在窗口外),滚轮和拖拽到边缘才有意义。
    pub(crate) overflow: bool,
    /// 触控板像素滚动的累计量。
    pub(crate) wheel_acc: f32,
    /// 光标曾移到这个页签的 × 上;关掉页签后布局滑动、光标没动时,不让点击落到新滑来的 ×。
    pub(crate) close_armed: Option<Id>,
    /// 拖拽到边缘时上一次自动滚动的时间。
    pub(crate) last_auto: Option<std::time::Instant>,
    /// 控件子树当前对应的页签顺序(`diff` 用来按 ID 重排)。
    pub(crate) tree_ids: Vec<Id>,
    /// 左键在哪个页签的 × 上按下;同一个 × 上松开才算关闭。
    pub(crate) pressed_close: Option<Id>,
}

impl<Id> Default for State<Id> {
    fn default() -> Self {
        Self {
            hover: HashMap::new(),
            drag: None,
            drag_lost: false,
            first: None,
            layout_key: None,
            overflow: false,
            wheel_acc: 0.0,
            close_armed: None,
            last_auto: None,
            tree_ids: Vec::new(),
            pressed_close: None,
        }
    }
}

impl<Id: Clone + Eq + Hash> State<Id> {
    pub(crate) fn retain(&mut self, ids: &[Id]) {
        let keep: HashSet<&Id> = ids.iter().collect();
        self.hover.retain(|id, _| keep.contains(id));
        if self
            .close_armed
            .as_ref()
            .is_some_and(|id| !keep.contains(id))
        {
            self.close_armed = None;
        }
        if self.drag.as_ref().is_some_and(|d| !keep.contains(&d.id)) {
            self.drag_lost |= self.drag.take().is_some_and(|d| d.confirmed);
        }
    }

    pub(crate) fn set_target(&mut self, id: &Id, title: bool, close: bool) {
        if !title && !close && !self.hover.contains_key(id) {
            return;
        }
        let hover = self.hover.entry(id.clone()).or_default();
        hover.title_on = title;
        hover.close_on = close;
    }

    pub(crate) fn progress(&self, id: &Id) -> (f32, f32) {
        self.hover
            .get(id)
            .map_or((0.0, 0.0), |h| (h.title, h.close))
    }

    pub(crate) fn animating(&self) -> bool {
        self.hover.values().any(Hover::animating)
    }

    pub(crate) fn advance(&mut self) -> bool {
        for h in self.hover.values_mut() {
            h.title = step(h.title, target(h.title_on));
            h.close = step(h.close, target(h.close_on));
        }
        self.animating()
    }

    pub(crate) fn press(&mut self, id: Id, at: Point, epoch: u64) {
        self.drag = Some(Drag {
            id,
            pressed_at: at,
            epoch,
            confirmed: false,
        });
    }

    /// 按下后正在拖的页签(不论是否已越过确认阈值)。
    pub(crate) fn pressed_id(&self) -> Option<&Id> {
        self.drag.as_ref().map(|d| &d.id)
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.confirmed)
    }

    pub(crate) fn drag_to(
        &mut self,
        at: Point,
        over: Option<(&Id, usize)>,
    ) -> Vec<TabBarEvent<Id>> {
        let mut events = Vec::new();
        let Some(drag) = &mut self.drag else {
            return events;
        };
        if !drag.confirmed {
            let from = (drag.pressed_at.x, drag.pressed_at.y);
            if !tab_drag_past_threshold(from, (at.x, at.y)) {
                return events;
            }
            drag.confirmed = true;
            events.push(TabBarEvent::DragStart);
        }
        if let Some((id, to)) = over
            && *id != drag.id
        {
            events.push(TabBarEvent::Move {
                id: drag.id.clone(),
                to,
            });
        }
        events
    }

    /// 结束拖拽;只有确认过的拖拽才需要告诉宿主。
    pub(crate) fn release(&mut self) -> Option<TabBarEvent<Id>> {
        self.drag
            .take()
            .filter(|d| d.confirmed)
            .map(|_| TabBarEvent::DragEnd)
    }

    /// 宿主递增 epoch 表示"指针已在别处松开";另外补发丢失拖拽的结束事件。
    pub(crate) fn sync_epoch(&mut self, epoch: u64) -> Option<TabBarEvent<Id>> {
        if std::mem::take(&mut self.drag_lost) {
            return Some(TabBarEvent::DragEnd);
        }
        if self.drag.as_ref().is_some_and(|d| d.epoch != epoch) {
            return self.release();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_the_tab_list_drops_every_trace_of_the_old_ids() {
        let mut s = State::default();
        s.set_target(&1, true, false);
        s.advance();
        s.press(1, Point::new(0.0, 0.0), 0);
        s.retain(&[2, 3]);
        assert_eq!(s.progress(&1), (0.0, 0.0));
        assert_eq!(s.drag_to(Point::new(50.0, 0.0), Some((&2, 0))), vec![]);
    }

    #[test]
    fn a_confirmed_drag_that_loses_its_tab_still_reports_its_end() {
        let mut s = State::default();
        s.press(1, Point::new(0.0, 0.0), 0);
        s.drag_to(Point::new(50.0, 0.0), None);
        s.retain(&[2]);
        assert_eq!(s.sync_epoch(0), Some(TabBarEvent::DragEnd));
        assert_eq!(s.sync_epoch(0), None);
    }

    #[test]
    fn jitter_under_the_threshold_never_moves() {
        let mut s = State::default();
        s.press(1, Point::new(10.0, 10.0), 0);
        assert_eq!(s.drag_to(Point::new(13.0, 10.0), Some((&2, 1))), vec![]);
        assert_eq!(s.release(), None);
    }

    #[test]
    fn a_real_drag_starts_moves_and_ends() {
        let mut s = State::default();
        s.press(1, Point::new(10.0, 10.0), 0);
        assert_eq!(
            s.drag_to(Point::new(40.0, 10.0), Some((&2, 1))),
            vec![TabBarEvent::DragStart, TabBarEvent::Move { id: 1, to: 1 }]
        );
        assert_eq!(s.release(), Some(TabBarEvent::DragEnd));
    }

    #[test]
    fn a_new_epoch_drops_the_drag() {
        let mut s = State::default();
        s.press(1, Point::new(0.0, 0.0), 4);
        s.drag_to(Point::new(50.0, 0.0), None);
        assert_eq!(s.sync_epoch(4), None);
        assert_eq!(s.sync_epoch(5), Some(TabBarEvent::DragEnd));
        assert_eq!(s.drag_to(Point::new(90.0, 0.0), Some((&2, 1))), vec![]);
    }

    #[test]
    fn hover_converges_and_stops_asking_for_frames() {
        let mut s = State::<u8>::default();
        s.set_target(&1, true, false);
        let mut frames = 0;
        while s.advance() {
            frames += 1;
            assert!(frames < 20);
        }
        assert_eq!(s.progress(&1), (1.0, 0.0));
    }
}
