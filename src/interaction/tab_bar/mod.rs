//! 整条页签栏控件:页签的悬停、拖拽与横向滚动都按**稳定 ID** 存在控件里,
//! 应用不持有任何页签交互状态。

mod state;
#[cfg(test)]
mod tests;
mod widget;

pub use widget::{Tab, TabBar};

/// 页签栏发给宿主的事件。一律带页签 ID,不带下标;宿主找不到 ID 时忽略即可。
#[derive(Debug, Clone, PartialEq)]
pub enum TabBarEvent<Id> {
    Select(Id),
    Close(Id),
    /// 把 `id` 挪到完整列表的第 `to` 个位置。
    Move {
        id: Id,
        to: usize,
    },
    /// 拖拽越过确认阈值。
    DragStart,
    DragEnd,
    ContextMenu(Id),
}
