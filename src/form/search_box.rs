//! 统一搜索框:文本输入框 + 内嵌搜索按钮共享同一圈边框,参照 Dozer 首页项目列表
//! 搜索框的原始设计——
//! 输入框本身透明无边框,由外层容器统一画一圈边框/底色;边框高亮由
//! `highlight` 参数决定(调用方通常传"真实聚焦 || 已生效的搜索词非空"),
//! 不看 iced 内部 `text_input::Status`。应用侧各面板(如 Todo/文件树/Git Log/
//! 会话列表)的搜索框统一收敛到这份实现,避免各面板各画一套、视觉
//! 逐渐漂移。
//!
//! 搜索按钮与 Todo 列表搜索按钮统一:去掉圆角方底与边框,只保留图标,
//! 悬停由 dim 平滑过渡到 gold。点击按钮或输入框里按回车提交后,按钮图标
//! 短暂换成旋转加载圈(约 0.3 秒,与 Todo 列表搜索一致);系统开启
//! "减少动态效果"时跳过动画。

use std::time::Duration;

use crate::interaction::icons;
use iced_widget::canvas;
use iced_widget::core::keyboard::{self, Key, key::Named};
use iced_widget::core::mouse;
use iced_widget::core::widget::{self, tree};
use iced_widget::core::Renderer as _;
use iced_widget::core::{
    Border, Clipboard, Color, Element, Event, Layout, Length, Point, Rectangle, Shell, Size,
    Vector, layout, time::Instant, window,
};

/// 加载动画持续时长(与 Todo 网页搜索按钮的 `SEARCH_MS` 对齐)。
const SEARCH_PULSE: Duration = Duration::from_millis(300);
/// 加载圈旋转一周期时长(与 Todo `.search-spinner` 的 0.6s 对齐)。
const SPINNER_PERIOD: Duration = Duration::from_millis(600);
/// 加载动画帧间隔,约 30 FPS(与 `feedback::math_curve` 的节奏一致)。
const SPINNER_FRAME: Duration = Duration::from_millis(33);

#[allow(clippy::too_many_arguments)]
pub fn view<'a, Message: Clone + 'a>(
    placeholder: &str,
    value: &'a str,
    id: Option<widget::Id>,
    highlight: bool,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
    submit_hover_t: f32,
    on_submit_hover: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer> {
    view_inner(
        placeholder,
        value,
        id,
        highlight,
        on_input,
        on_submit,
        submit_hover_t,
        on_submit_hover,
        None,
    )
}

/// `view` 的变体:允许在输入区左前方(同一圈边框内)内嵌一个引导位
/// (`prefix`,通常是分类筛选等带下拉的 segment)。`None` 时与 `view`
/// 完全等同——现有无引导位的调用方无需改任何代码。带 `prefix` 时常配
/// 合屏幕点选的下拉浮层使用(浮层由调用方另叠)。
#[allow(clippy::too_many_arguments)]
pub fn view_with_prefix<'a, Message: Clone + 'a>(
    placeholder: &str,
    value: &'a str,
    id: Option<widget::Id>,
    highlight: bool,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
    submit_hover_t: f32,
    on_submit_hover: impl Fn(bool) -> Message + 'a,
    prefix: Option<Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer>>,
) -> Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer> {
    view_inner(
        placeholder,
        value,
        id,
        highlight,
        on_input,
        on_submit,
        submit_hover_t,
        on_submit_hover,
        prefix,
    )
}

#[allow(clippy::too_many_arguments)]
fn view_inner<'a, Message: Clone + 'a>(
    placeholder: &str,
    value: &'a str,
    id: Option<widget::Id>,
    highlight: bool,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
    submit_hover_t: f32,
    on_submit_hover: impl Fn(bool) -> Message + 'a,
    prefix: Option<Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer>>,
) -> Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer> {
    let colors = crate::theme::color::current();
    let mut input = iced_widget::text_input(placeholder, value)
        .on_input(on_input)
        .on_submit(on_submit.clone())
        .size(crate::theme::font::body())
        .padding(0)
        .style(move |_t: &iced_widget::Theme, _status| {
            // 边框/底色由外层容器统一画(见下),输入框自己恒透明——
            // 不看 `status.focused`,高亮完全交给调用方传入的 `highlight`。
            iced_widget::text_input::Style {
                background: Color::TRANSPARENT.into(),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 0.0.into(),
                },
                icon: colors.dim,
                placeholder: colors.dim,
                value: colors.cream,
                selection: crate::theme::color::mix(colors.gold, colors.card, 0.6),
            }
        });
    if let Some(id) = id {
        input = input.id(id);
    }
    let field: Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer> = input.into();

    // 与 Todo 列表搜索按钮一致:无圆角方底、无边框,只留图标;悬停 dim→gold
    // 仍由 `icon_button_entry` 的 `hover_t` 负责。
    let submit_button = icons::icon_button_entry(
        icons::IconKind::Search,
        crate::theme::icon_size::row(),
        false,
        false,
        submit_hover_t,
        false,
        crate::theme::icon_size::row() + 12.0,
        true,
        on_submit,
        on_submit_hover,
        "搜索",
    );

    let content_h = crate::theme::icon_size::row() + 12.0;
    // `spacing` 只在带前缀时拉开:无前缀时保持"输入区紧贴右侧提交按钮"的
    // 既有观感(默认 `view` 行为不变),避免旁支搜索框整体内距被改动。
    let with_prefix = prefix.is_some();
    let prefix_cell: Option<Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer>> =
        prefix.map(|p| {
            // 引导位独占一行内容高,与输入区共用外圈边框;右侧留一条缝与文字
            // 区分(分割线由调用方自带,这里克制不加第二道竖线)。
            iced_widget::container(p)
                .height(Length::Fill)
                .align_y(iced_widget::core::alignment::Vertical::Center)
                .into()
        });
    let content: Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer> =
        iced_widget::container(
            iced_widget::row![
                prefix_cell,
                iced_widget::container(field)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(iced_widget::core::alignment::Vertical::Center)
                    .align_x(iced_widget::core::alignment::Horizontal::Left),
                iced_widget::container(submit_button)
                    .align_y(iced_widget::core::alignment::Vertical::Center),
            ]
            .spacing(if with_prefix { 8.0 } else { 0.0 })
            .width(Length::Fill)
            .height(Length::Fixed(content_h))
            .align_y(iced_widget::core::Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(content_h + 12.0))
        .padding([6, 8])
        .style(
            move |_t: &iced_widget::Theme| iced_widget::container::Style {
                background: Some(colors.bg.into()),
                border: Border {
                    color: if highlight {
                        colors.gold
                    } else {
                        colors.border
                    },
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..iced_widget::container::Style::default()
            },
        )
        .into();

    Element::new(SearchBox { content })
}

/// 外层包装:承载搜索提交后的短暂加载动画状态,自身不改变布局。
struct SearchBox<'a, Message> {
    content: Element<'a, Message, iced_widget::Theme, iced_renderer::Renderer>,
}

#[derive(Debug, Default)]
struct SearchBoxState {
    pulse: Option<Pulse>,
}

#[derive(Debug, Clone, Copy)]
struct Pulse {
    started: Instant,
    until: Instant,
}

impl SearchBoxState {
    /// 当前这一帧要画的旋转角进度(0..1);不在动画期间返回 `None`。
    fn spinner_progress(&self, now: Instant) -> Option<f32> {
        let pulse = self.pulse?;
        if now >= pulse.until {
            return None;
        }
        let elapsed = now.saturating_duration_since(pulse.started).as_secs_f32();
        let period = SPINNER_PERIOD.as_secs_f32();
        Some((elapsed % period) / period)
    }
}

/// 触发一次加载动画;开启"减少动态效果"时跳过(不置脉冲状态、不请求重绘)。
fn start_pulse(state: &mut SearchBoxState, now: Instant, reduce_motion: bool) -> bool {
    if reduce_motion {
        state.pulse = None;
        return false;
    }
    state.pulse = Some(Pulse {
        started: now,
        until: now + SEARCH_PULSE,
    });
    true
}

/// 下一次旋转动画重绘的时刻(约 30 FPS,不超过动画结束时刻)。
fn next_spinner_redraw(now: Instant, until: Instant) -> Instant {
    (now + SPINNER_FRAME).min(until)
}

/// 系统是否开启"减少动态效果"。macOS 读 `NSWorkspace` 的无障碍显示配置;
/// 其它平台暂回退为 false(调用方仍可按各平台能力扩展)。
#[cfg(target_os = "macos")]
fn reduced_motion_enabled() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(not(target_os = "macos"))]
fn reduced_motion_enabled() -> bool {
    false
}

/// 提交按钮的布局矩形。搜索框结构固定:外层容器 → row → 最后一个子项(提交
/// 按钮容器)→ 按钮(MouseArea / Tooltip 均透明布局,返回内容的矩形)。
fn submit_button_bounds(layout: Layout<'_>) -> Option<Rectangle> {
    let row = layout.children().next()?;
    let submit_cell = row.children().next_back()?;
    let button = submit_cell.children().next().unwrap_or(submit_cell);
    Some(button.bounds())
}

/// 把旋转加载圈画到按钮位置:先用搜索框底色盖住原搜索图标,再画底环 + 金色
/// 转动的四分之一圆弧(视觉对齐 Todo `.search-spinner`)。
fn draw_spinner(
    renderer: &mut iced_renderer::Renderer,
    button_bounds: Rectangle,
    progress: f32,
) {
    let colors = crate::theme::color::current();
    renderer.fill_quad(
        iced_widget::core::renderer::Quad {
            bounds: button_bounds,
            border: Border::default(),
            shadow: iced_widget::core::Shadow::default(),
            snap: false,
        },
        colors.bg,
    );

    let size = button_bounds.size();
    let mut frame = canvas::Frame::new(renderer, size);
    let center = Point::new(size.width / 2.0, size.height / 2.0);
    let scale = crate::theme::icon_size::scale();
    let radius = 7.0 * scale;
    let stroke_width = 2.0 * scale;
    frame.stroke(
        &canvas::Path::circle(center, radius),
        canvas::Stroke::default()
            .with_color(colors.border)
            .with_width(stroke_width),
    );
    let start = -std::f32::consts::FRAC_PI_2 + progress * std::f32::consts::TAU;
    let end = start + std::f32::consts::TAU * 0.25;
    let arc = canvas::Path::new(|b| {
        b.arc(canvas::path::Arc {
            center,
            radius,
            start_angle: iced_widget::core::Radians(start),
            end_angle: iced_widget::core::Radians(end),
        })
    });
    frame.stroke(
        &arc,
        canvas::Stroke::default()
            .with_color(colors.gold)
            .with_width(stroke_width),
    );
    let geometry = frame.into_geometry();

    use iced_widget::graphics::geometry::Renderer as _;
    renderer.with_translation(Vector::new(button_bounds.x, button_bounds.y), |renderer| {
        renderer.draw_geometry(geometry);
    });
}

impl<'a, Message: Clone + 'a>
    widget::Widget<Message, iced_widget::Theme, iced_renderer::Renderer>
    for SearchBox<'a, Message>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SearchBoxState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SearchBoxState::default())
    }

    fn children(&self) -> Vec<tree::Tree> {
        vec![tree::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut tree::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut tree::Tree,
        renderer: &iced_renderer::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut tree::Tree,
        layout: Layout<'_>,
        renderer: &iced_renderer::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut tree::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced_renderer::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let was_captured = shell.is_event_captured();
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let state = tree.state.downcast_mut::<SearchBoxState>();

        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let now = *now;
                match state.pulse {
                    Some(pulse) if now < pulse.until => {
                        shell.request_redraw_at(next_spinner_redraw(now, pulse.until));
                    }
                    Some(_) => state.pulse = None,
                    None => {}
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter),
                ..
            }) if !was_captured && shell.is_event_captured() => {
                // 输入框聚焦时按回车:`text_input` 已发布 `on_submit` 并捕获事件。
                if start_pulse(state, Instant::now(), reduced_motion_enabled()) {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if !was_captured && shell.is_event_captured() =>
            {
                // 点击提交按钮:按钮自身发布 `on_submit` 并捕获释放事件。
                let over_submit = cursor
                    .position_over(
                        submit_button_bounds(layout).unwrap_or_else(|| layout.bounds()),
                    )
                    .is_some();
                if over_submit
                    && start_pulse(state, Instant::now(), reduced_motion_enabled())
                {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &tree::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced_renderer::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &tree::Tree,
        renderer: &mut iced_renderer::Renderer,
        theme: &iced_widget::Theme,
        style: &iced_widget::core::renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<SearchBoxState>();
        let Some(progress) = state.spinner_progress(Instant::now()) else {
            return;
        };
        if let Some(bounds) = submit_button_bounds(layout) {
            draw_spinner(renderer, bounds, progress);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut tree::Tree,
        layout: Layout<'b>,
        renderer: &iced_renderer::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced_widget::core::overlay::Element<'b, Message, iced_widget::Theme, iced_renderer::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_runs_for_three_hundred_ms_unless_reduced_motion() {
        let now = Instant::now();
        let mut state = SearchBoxState::default();

        assert!(start_pulse(&mut state, now, false));
        assert_eq!(state.pulse.unwrap().until, now + Duration::from_millis(300));
        assert!(state.spinner_progress(now).is_some());
        assert!(state.spinner_progress(now + Duration::from_millis(299)).is_some());
        assert!(state.spinner_progress(now + Duration::from_millis(300)).is_none());

        let mut reduced = SearchBoxState::default();
        assert!(!start_pulse(&mut reduced, now, true));
        assert!(reduced.pulse.is_none());
        assert!(reduced.spinner_progress(now).is_none());
    }

    #[test]
    fn spinner_redraw_is_paced_and_never_passes_the_end() {
        let now = Instant::now();
        let until = now + SEARCH_PULSE;
        assert_eq!(next_spinner_redraw(now, until), now + SPINNER_FRAME);
        let near_end = until - Duration::from_millis(5);
        assert_eq!(next_spinner_redraw(near_end, until), until);
    }

    #[test]
    fn spinner_progress_wraps_with_six_hundred_ms_period() {
        let now = Instant::now();
        let mut state = SearchBoxState::default();
        start_pulse(&mut state, now, false);
        let p0 = state.spinner_progress(now).unwrap();
        let p_quarter = state
            .spinner_progress(now + Duration::from_millis(150))
            .unwrap();
        assert!((p0 - 0.0).abs() < 1e-6);
        assert!((p_quarter - 0.25).abs() < 1e-4);
    }
}
