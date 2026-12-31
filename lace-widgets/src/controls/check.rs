//! Check boxes and radio buttons (`_primitives.check_box`, `radio_button`).

use std::rc::Rc;

use gpui_kit::gpui::{
    div, linear_color_stop, linear_gradient, prelude::FluentBuilder, px, Div, Hsla, App, ElementId, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};

use super::interaction::Interaction;
use crate::glyph;
use crate::style::paint::scaled_radius;
use crate::style::rules;
use crate::style::{hsla, ActiveStyle, LaceStyle, State};

/// Indicator side at font scale 1, px (Fusion's `PM_IndicatorWidth` at 96 dpi).
pub const INDICATOR: f32 = 14.0;
/// Radio indicator side, px. A circle reads smaller than a square of the
/// same side, so the radio is a step larger than the check box.
pub const RADIO: f32 = 16.0;
/// Gap between an indicator and its label, px.
pub const LABEL_GAP: f32 = 6.0;

/// A check state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    /// Off.
    #[default]
    Unchecked,
    /// Partially checked (a tri-state parent).
    Partial,
    /// On.
    Checked,
}

impl CheckState {
    /// The next state a click moves to; `tristate` boxes cycle through partial.
    pub fn next(self, tristate: bool) -> Self {
        match (self, tristate) {
            (Self::Unchecked, true) => Self::Partial,
            (Self::Partial, _) => Self::Checked,
            (Self::Unchecked, false) => Self::Checked,
            (Self::Checked, _) => Self::Unchecked,
        }
    }

    fn apply(self, s: State) -> State {
        match self {
            Self::Unchecked => s,
            Self::Partial => s.with_partial(true),
            Self::Checked => s.with_checked(true),
        }
    }
}

/// A faint inner shadow along an indicator's top edge (modern look only):
/// an overlay inside the border, `radius` px corners (`None`: a pill).
pub(crate) fn inner_shadow(style: &LaceStyle, radius: Option<f32>) -> Option<Div> {
    if !style.modern_look {
        return None;
    }
    let a = if style.is_light { 0.08 } else { 0.176 };
    let from = Hsla { h: 0.0, s: 0.0, l: 0.0, a };
    let to = Hsla { a: 0.0, ..from };
    let d = div().absolute().top_0().left_0().right_0().bottom_0()
        .bg(linear_gradient(180.0, linear_color_stop(from, 0.0), linear_color_stop(to, 0.55)));
    Some(match radius {
        Some(r) => d.rounded(px(r)),
        None => d.rounded_full(),
    })
}

/// The check-box indicator alone, `size` px, for state `s` — item views use
/// it for their check column.
pub fn check_indicator(style: &LaceStyle, s: State, size: f32) -> impl IntoElement {
    let ind = rules::check_box(style, s);
    let glyph_color = hsla(ind.glyph);
    let k = style.font_scale;
    let (checked, partial) = (s.checked, s.partial && !s.checked);
    div()
        .size(px(size))
        .flex_none()
        .relative()
        .rounded(px(scaled_radius(style, size)))
        .bg(hsla(ind.fill))
        .border_1()
        .border_color(hsla(ind.line))
        .children(inner_shadow(style, Some((scaled_radius(style, size) - 1.0).max(0.0))))
        .when(checked, |d| d.child(glyph::painter(move |b, window, _| glyph::paint_check_at(window, b, glyph_color, k))))
        .when(partial, |d| d.child(glyph::painter(move |b, window, _| glyph::paint_dash_at(window, b, glyph_color, k))))
}

/// The radio indicator alone.
pub fn radio_indicator(style: &LaceStyle, s: State, size: f32) -> impl IntoElement {
    let ind = rules::radio(style, s);
    let on = s.checked;
    // Lace's dot is 44% of the indicator. Rounded to a whole pixel with the
    // same parity as `size`, so the gap around it is whole and the dot lands
    // dead centre instead of snapping half a pixel to one side. A small one
    // (a zoomed-out canvas) keeps the share itself: whole pixels would make
    // the dot fill it.
    let dot = if style.font_scale < 1.0 {
        size * 0.44
    } else {
        let d = (size * 0.44).round();
        if (size - d) % 2.0 == 0.0 { d } else { d + 1.0 }
    };
    div()
        .size(px(size))
        .flex_none()
        .relative()
        .rounded_full()
        .bg(hsla(ind.fill))
        .border(px(if on { (1.5 * style.font_scale).max(1.0) } else { 1.0 }))
        .border_color(hsla(ind.line))
        .children(inner_shadow(style, None))
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| d.child(div().size(px(dot)).rounded_full().bg(hsla(ind.glyph))))
}

type Toggle = Rc<dyn Fn(CheckState, &mut Window, &mut App)>;

/// A `QCheckBox`: indicator and label; optionally tri-state.
#[derive(IntoElement)]
pub struct CheckBox {
    id: ElementId,
    label: Option<SharedString>,
    value: CheckState,
    tristate: bool,
    disabled: bool,
    wrap: bool,
    forced: Option<State>,
    on_change: Option<Toggle>,
}

impl CheckBox {
    /// A check box.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            value: CheckState::Unchecked,
            tristate: false,
            disabled: false,
            wrap: false,
            forced: None,
            on_change: None,
        }
    }

    /// Label text.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Checked or not.
    pub fn checked(mut self, on: bool) -> Self {
        self.value = if on { CheckState::Checked } else { CheckState::Unchecked };
        self
    }

    /// The full check state.
    pub fn value(mut self, value: CheckState) -> Self {
        self.value = value;
        self
    }

    /// Break a label that is wider than the room there is into lines, and
    /// grow taller for them, instead of running out of it.
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Cycle through the partial state on click.
    pub fn tristate(mut self, tristate: bool) -> Self {
        self.tristate = tristate;
        self
    }

    /// Disable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Paint in `state` regardless of the pointer.
    pub fn state(mut self, state: State) -> Self {
        self.forced = Some(state);
        self
    }

    /// Called with the new state on click or Space.
    pub fn on_change(mut self, f: impl Fn(CheckState, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for CheckBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ix = Interaction::new(self.id.clone(), window, cx)
            .focusable(&self.id, window, cx)
            .force(self.forced);
        let s = self.value.apply(ix.state(window, cx).with_disabled(self.disabled));
        let s = match self.forced {
            Some(f) => s.union(f),
            None => s,
        };
        let style = cx.lace().clone();
        let text = style.pal(s).window_text;
        let ring = s.has_focus().then(|| crate::style::paint::focus_ring(&style, s));
        let height = px(style.control_height - 4.0 * style.font_scale);
        let wrap = self.wrap;
        let el = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .gap(px(LABEL_GAP * style.font_scale))
            .map(|d| if wrap { d.min_w_0().min_h(height) } else { d.flex_none().h(height) })
            .px(px(2. * style.font_scale))
            .rounded(px(style.control_radius))
            .text_size(px(style.font_size))
            .text_color(hsla(text))
            .child(check_indicator(&style, s, INDICATOR * style.font_scale))
            .when_some(self.label, |d, l| {
                if wrap {
                    let line = px(style.font_size * WRAPPED_LINE);
                    d.child(div().min_w_0().whitespace_normal().line_height(line).child(l))
                } else {
                    d.child(l)
                }
            })
            .when_some(ring, |d, r| d.border(px(1.)).border_color(hsla(r)));
        let el = ix.bind(el, s.disabled);
        match self.on_change {
            Some(f) if !s.disabled => {
                let (value, tri) = (self.value, self.tristate);
                let key = f.clone();
                el.on_click(move |_, window, cx| f(value.next(tri), window, cx)).on_key_down(
                    move |ev, window, cx| {
                        if ev.keystroke.key == "space" {
                            key(value.next(tri), window, cx);
                            cx.stop_propagation();
                        }
                    },
                )
            }
            _ => el,
        }
    }
}

type RadioSelect = dyn Fn(&mut Window, &mut App);

/// Line height of a wrapped label, times its text size.
const WRAPPED_LINE: f32 = 1.35;

/// A `QRadioButton`.
#[derive(IntoElement)]
pub struct RadioButton {
    id: ElementId,
    label: Option<SharedString>,
    checked: bool,
    disabled: bool,
    forced: Option<State>,
    on_select: Option<Rc<RadioSelect>>,
}

impl RadioButton {
    /// A radio button.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), label: None, checked: false, disabled: false, forced: None, on_select: None }
    }

    /// Label text.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Selected or not.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    /// Disable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Paint in `state` regardless of the pointer.
    pub fn state(mut self, state: State) -> Self {
        self.forced = Some(state);
        self
    }

    /// Called when the user selects it.
    pub fn on_select(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for RadioButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ix = Interaction::new(self.id.clone(), window, cx)
            .focusable(&self.id, window, cx)
            .force(self.forced);
        let s = ix.state(window, cx).union(State {
            checked: self.checked,
            disabled: self.disabled,
            ..State::NORMAL
        });
        let style = cx.lace().clone();
        let text = style.pal(s).window_text;
        let ring = s.has_focus().then(|| crate::style::paint::focus_ring(&style, s));
        let el = div()
            .id(self.id.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(LABEL_GAP * style.font_scale))
            .h(px(style.control_height - 4.0 * style.font_scale))
            .px(px(2. * style.font_scale))
            .rounded(px(style.control_radius))
            .text_size(px(style.font_size))
            .text_color(hsla(text))
            .child(radio_indicator(&style, s, RADIO * style.font_scale))
            .when_some(self.label, |d, l| d.child(l))
            .when_some(ring, |d, r| d.border(px(1.)).border_color(hsla(r)));
        let el = ix.bind(el, s.disabled);
        match self.on_select {
            Some(f) if !s.disabled => {
                let key = f.clone();
                el.on_click(move |_, window, cx| f(window, cx)).on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "space" {
                        key(window, cx);
                        cx.stop_propagation();
                    }
                })
            }
            _ => el,
        }
    }
}
