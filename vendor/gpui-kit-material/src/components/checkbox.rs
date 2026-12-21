//! M3 checkbox over GPUI Base's tri-state checkbox behavior.
//!
//! An 18dp container with 2dp corners and a 2dp outline inside a 40dp state
//! layer and a 48dp target. Selecting fills the container on the fast
//! effects spring while the check mark draws along its path on the fast
//! spatial spring; switching between checked and indeterminate morphs the
//! mark between the check and the dash. Reduced motion lands the mark at
//! once and keeps the short fill fade. Base owns activation (pointer, Space,
//! Enter), focus and the checkbox role with its mixed state.
use super::InteractionPreview;
use super::interaction::ButtonFocusRing;
use super::labeled::{ControlLabel, LabelPosition, required_label};
use super::radio::selection_paint;
use super::ripple::Ripple;
use crate::{
    color::ColorRole,
    motion::{self, MotionToken},
    theme::color,
    tokens::{state, typography::rem},
};
use gpui::{prelude::*, *};
pub use gpui_base::CheckboxState;
use std::rc::Rc;

/// Checkbox geometry, in dp.
const CONTAINER: f32 = 18.;
const CORNER: f32 = 2.;
const OUTLINE: f32 = 2.;
const MARK_STROKE: f32 = 2.;
const STATE_LAYER: f32 = 40.;
const TARGET: f32 = 48.;

/// The mark's three points in the 18dp container: the `check_small` and
/// `check_indeterminate_small` symbols' center lines (their 24dp boxes hold
/// the container 3dp in).
const CHECK: [(f32, f32); 3] = [(4., 9.), (7., 12.), (14.3, 4.7)];
const DASH: [(f32, f32); 3] = [(4., 9.), (9., 9.), (14., 9.)];

/// The mark's points at `morph` (0 check, 1 dash).
fn mark_points(morph: f32) -> [(f32, f32); 3] {
    let t = morph.clamp(0., 1.);
    std::array::from_fn(|i| {
        let (a, b) = (CHECK[i], DASH[i]);
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
    })
}

/// The polyline through `points` cut to the `progress` fraction of its
/// length (0 nothing, 1 all of it).
fn partial_polyline_points(points: [(f32, f32); 3], progress: f32) -> ([(f32, f32); 3], usize) {
    let progress = if progress.is_finite() {
        progress.clamp(0., 1.)
    } else {
        0.
    };
    let segment = |a: (f32, f32), b: (f32, f32)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let lengths = [segment(points[0], points[1]), segment(points[1], points[2])];
    let mut remaining = (lengths[0] + lengths[1]) * progress;
    let mut out = [points[0]; 3];
    let mut len = 1;
    for (i, length) in lengths.into_iter().enumerate() {
        if remaining <= 0. {
            break;
        }
        let (a, b) = (points[i], points[i + 1]);
        if remaining >= length {
            out[len] = b;
            len += 1;
            remaining -= length;
        } else {
            let f = if length > 0. { remaining / length } else { 0. };
            out[len] = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            len += 1;
            remaining = 0.;
        }
    }
    (out, len)
}

#[cfg(test)]
fn partial_polyline(points: [(f32, f32); 3], progress: f32) -> Vec<(f32, f32)> {
    let (out, len) = partial_polyline_points(points, progress);
    out[..len].to_vec()
}

/// The colors of a checkbox in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CheckboxPaint {
    /// The selected container.
    container: Rgba,
    mark: Rgba,
    /// The unselected outline at rest and while active.
    outline: Rgba,
    outline_active: Rgba,
    hover: Rgba,
    focus: Rgba,
    press: Rgba,
    /// The ripple's content color, as the state layers use.
    ripple: Rgba,
}

/// M3 checkbox colors: primary (error) container with an on-primary
/// (on-error) mark; an on-surface-variant (error) outline; disabled
/// containers and outlines at on-surface 38% with a surface mark. State
/// layers follow the shared selection-control policy.
fn checkbox_paint(selected: bool, enabled: bool, error: bool) -> CheckboxPaint {
    let accent = if error {
        ColorRole::ERROR
    } else {
        ColorRole::PRIMARY
    };
    if !enabled {
        let disabled = state::disabled(color(ColorRole::ON_SURFACE));
        let clear = Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.,
        };
        return CheckboxPaint {
            container: disabled,
            mark: color(ColorRole::SURFACE),
            outline: disabled,
            outline_active: disabled,
            hover: clear,
            focus: clear,
            press: clear,
            ripple: disabled,
        };
    }
    let layers = selection_paint(selected, true, accent, error);
    let accent_color = color(accent);
    let (outline, outline_active) = if error {
        (accent_color, accent_color)
    } else if !selected {
        (layers.ink, layers.ink_active)
    } else {
        (
            color(ColorRole::ON_SURFACE_VARIANT),
            color(ColorRole::ON_SURFACE),
        )
    };
    CheckboxPaint {
        container: accent_color,
        mark: color(if error {
            ColorRole::ON_ERROR
        } else {
            ColorRole::ON_PRIMARY
        }),
        outline,
        outline_active,
        hover: layers.hover,
        focus: layers.focus,
        // The kit's checkbox presses in its hover layer's role, and ripples in
        // the other one (the radio button has them the other way around).
        press: layers.focus,
        ripple: if error {
            accent_color
        } else if selected {
            color(ColorRole::ON_SURFACE)
        } else {
            accent_color
        },
    }
}

type Change = Rc<dyn Fn(&CheckboxState, &mut Window, &mut App)>;

/// Controlled tri-state M3 checkbox. Activation reports the next state:
/// unchecked and indeterminate become checked, checked becomes unchecked.
///
/// # Example
///
/// ```
/// use gpui_kit_material::prelude::*;
///
/// let terms = MaterialCheckbox::new("terms", "I accept the terms")
///     .show_label(true)
///     .checked(true)
///     .on_change(|state, _window, _cx| {
///         println!("Accepted: {}", *state == CheckboxState::Checked);
///     });
/// let all = MaterialCheckbox::new("all", "Select all").state(CheckboxState::Indeterminate);
/// # let _ = (terms, all);
/// ```
#[derive(gpui::IntoElement)]
pub struct MaterialCheckbox {
    id: ElementId,
    label: SharedString,
    state: CheckboxState,
    show_label: bool,
    label_position: LabelPosition,
    required: bool,
    error: bool,
    disabled: bool,
    preview: Option<InteractionPreview>,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    on_change: Option<Change>,
}

impl MaterialCheckbox {
    /// `label` is the checkbox's accessible name.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state: CheckboxState::Unchecked,
            show_label: false,
            label_position: LabelPosition::End,
            required: false,
            error: false,
            disabled: false,
            preview: None,
            focus: None,
            tab_stop: true,
            on_change: None,
        }
    }
    pub fn state(mut self, state: CheckboxState) -> Self {
        self.state = state;
        self
    }
    pub fn checked(self, checked: bool) -> Self {
        self.state(if checked {
            CheckboxState::Checked
        } else {
            CheckboxState::Unchecked
        })
    }
    /// Show the label beside the checkbox. Pressing it activates the checkbox.
    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }
    /// Which side a visible label sits on (default end).
    pub fn label_position(mut self, position: LabelPosition) -> Self {
        self.label_position = position;
        self
    }
    /// Mark the choice as required: the label and accessible name gain the
    /// required mark. Enforcing it belongs to the form that owns the value.
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }
    /// Paint the error colors, e.g. for a required choice left unchecked.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Render a static specimen in one forced interaction state. See
    /// [`InteractionPreview`].
    pub fn preview_state(mut self, state: InteractionPreview) -> Self {
        self.preview = Some(state);
        self
    }
    /// Use a caller-owned focus handle.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }
    /// Called with the next state when the checkbox is activated.
    pub fn on_change(
        mut self,
        f: impl Fn(&CheckboxState, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

const CHECKBOX_GROUP: &str = "material-checkbox";

/// The mark's last shape (0 check … 1 dash) and which of two morph
/// channels animates it; flipping the channel restarts the morph at its
/// target.
#[derive(Clone, Copy, PartialEq)]
struct MarkShape {
    shape: f32,
    channel: bool,
}

#[cfg(test)]
thread_local! {
    /// The last rendered (draw, morph) amounts.
    static MARK: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0., 0.)) };
}

/// The channels of a live checkbox, each on its own clock. A static specimen follows none,
/// and a checkbox that leaves one starts them over at their targets.
#[derive(Default)]
struct MarkChannels {
    draw: motion::TokenChannel<f32>,
    fill: motion::TokenChannel<f32>,
    /// The shape morphs on two channels: see `MarkShape::channel`.
    morph: [motion::TokenChannel<f32>; 2],
}

struct CheckboxMotion {
    shape: MarkShape,
    channels: Option<MarkChannels>,
}

/// What a checkbox keeps between frames, in one entity.
struct CheckboxKeyed {
    focus: Option<FocusHandle>,
    motion: Rc<std::cell::RefCell<CheckboxMotion>>,
}

impl RenderOnce for MaterialCheckbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_external_focus = self.focus.is_some();
        let keyed = window.use_keyed_state((self.id.clone(), "state"), cx, |_, cx| CheckboxKeyed {
            focus: (!has_external_focus).then(|| cx.focus_handle()),
            motion: Rc::new(std::cell::RefCell::new(CheckboxMotion {
                shape: MarkShape {
                    shape: 0.,
                    channel: false,
                },
                channels: None,
            })),
        });
        let focus = match self.focus {
            Some(focus) => focus,
            None => match keyed.read(cx).focus.clone() {
                Some(focus) => focus,
                None => keyed.update(cx, |keyed, cx| {
                    keyed.focus.get_or_insert_with(|| cx.focus_handle()).clone()
                }),
            },
        };
        let motion_handle = keyed.read(cx).motion.clone();
        let preview = self.preview;
        let disabled = self.disabled || preview.is_some_and(|p| p.is_disabled());
        let enabled = !disabled;
        let live = enabled && preview.is_none();
        let forced = |state| enabled && preview == Some(state);
        let keyboard_focus = forced(InteractionPreview::Focused)
            || (live && focus.is_focused(window) && window.last_input_was_keyboard());
        let selected = self.state != CheckboxState::Unchecked;
        let target = if selected { 1. } else { 0. };
        let (fill, draw, morph) = {
            let mut motion = motion_handle.borrow_mut();
            // An unchecking mark keeps the shape it had, so it retracts rather
            // than morphing on its way out.
            let previous = motion.shape;
            let shape_target = match self.state {
                CheckboxState::Checked => 0.,
                CheckboxState::Indeterminate => 1.,
                CheckboxState::Unchecked => previous.shape,
            };
            if preview.is_some() {
                motion.channels = None;
                (target, target, shape_target)
            } else {
                let channels = motion.channels.get_or_insert_with(Default::default);
                let draw = channels
                    .draw
                    .follow(target, MotionToken::FastSpatial, window, cx);
                // A mark drawing in from nothing takes its new shape at once:
                // only a visible mark morphs between the check and the dash.
                // Switching to the other morph channel starts it at its target.
                let channel = if selected && previous.shape != shape_target && draw <= 1e-3 {
                    !previous.channel
                } else {
                    previous.channel
                };
                if channel != previous.channel {
                    channels.morph[usize::from(channel)] = Default::default();
                }
                let fill = channels
                    .fill
                    .follow(target, MotionToken::FastEffects, window, cx);
                let morph = channels.morph[usize::from(channel)].follow(
                    shape_target,
                    MotionToken::FastSpatial,
                    window,
                    cx,
                );
                motion.shape = MarkShape {
                    shape: shape_target,
                    channel,
                };
                (fill, draw, morph)
            }
        };
        #[cfg(test)]
        MARK.with(|mark| mark.set((draw, morph)));
        let fill = fill.clamp(0., 1.);
        let paint = checkbox_paint(selected, enabled, self.error);
        let active = keyboard_focus
            || forced(InteractionPreview::Hovered)
            || forced(InteractionPreview::Pressed);
        let outline = if active {
            paint.outline_active
        } else {
            paint.outline
        };
        // The fill paints under the outline too, so the outline fades out as
        // the fill arrives instead of doubling a translucent container.
        let border = Rgba {
            a: outline.a * (1. - fill),
            ..outline
        };
        let background = Rgba {
            a: paint.container.a * fill,
            ..paint.container
        };
        let mark = (draw.is_finite() && draw > 0.).then(|| {
            let points = mark_points(morph);
            let mark_color = paint.mark;
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let (line, len) = partial_polyline_points(points, draw);
                    if len < 2 {
                        return;
                    }
                    let unit = bounds.size.width / CONTAINER;
                    let at = |(x, y): (f32, f32)| bounds.origin + point(unit * x, unit * y);
                    let mut path = PathBuilder::stroke(unit * MARK_STROKE);
                    path.move_to(at(line[0]));
                    for &p in &line[1..len] {
                        path.line_to(at(p));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, mark_color);
                    }
                },
            )
            .absolute()
            .inset_0()
        });
        let container = div()
            .when(cfg!(test), |c| {
                c.debug_selector(|| "checkbox-container".into())
            })
            .relative()
            .flex_shrink_0()
            .size(rem(CONTAINER))
            .rounded(rem(CORNER))
            .border(rem(OUTLINE))
            .border_color(border)
            .bg(background)
            .when(live && !selected && !self.error, |c| {
                let ink = paint.outline_active;
                c.group_hover(CHECKBOX_GROUP, move |style| style.border_color(ink))
            })
            .children(mark);
        let layer = div()
            .id("state-layer")
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(rem(STATE_LAYER))
            .rounded_full()
            .when(keyboard_focus, |layer| layer.bg(paint.focus))
            .when(forced(InteractionPreview::Hovered), |layer| {
                layer.bg(paint.hover)
            })
            .when(forced(InteractionPreview::Pressed), |layer| {
                layer.bg(paint.press)
            })
            .when(live && !keyboard_focus, |layer| {
                let (hover, press) = (paint.hover, paint.press);
                layer
                    .group_hover(CHECKBOX_GROUP, move |style| style.bg(hover))
                    .group_active(CHECKBOX_GROUP, move |style| style.bg(press))
            })
            .child(container);
        let layer = Ripple::new((self.id.clone(), "ripple"), layer)
            .round()
            .centered()
            .hit_extension(Edges::all(rem((TARGET - STATE_LAYER) / 2.)))
            .ink(paint.ripple)
            .disabled(!enabled)
            .specimen(preview.is_some());
        let ringed = ButtonFocusRing::new(layer, focus.clone(), enabled, rem(STATE_LAYER / 2.))
            .forced(forced(InteractionPreview::Focused));
        let on_change = self.on_change;
        let label = required_label(&self.label, self.required);
        let visible_label = self.show_label.then(|| {
            let next = if self.state == CheckboxState::Checked {
                CheckboxState::Unchecked
            } else {
                CheckboxState::Checked
            };
            let activate = on_change.clone().filter(|_| live).map(|on_change| {
                Rc::new(move |window: &mut Window, cx: &mut App| on_change(&next, window, cx))
                    as Rc<dyn Fn(&mut Window, &mut App)>
            });
            ControlLabel {
                id: self.id.clone(),
                label: label.clone(),
                supporting: None,
                position: self.label_position,
                error: self.error,
                disabled,
                fill: false,
                gap: if self.label_position == LabelPosition::Start {
                    16.
                } else {
                    0.
                },
                activate,
            }
        });
        let checkbox = gpui_base::Checkbox::new(self.id)
            .track_focus(&focus)
            .accessibility_label(label)
            .state(self.state)
            .disabled(disabled)
            .tab_stop(self.tab_stop && preview.is_none())
            .when_some(on_change.filter(|_| live), |checkbox, on_change| {
                checkbox.on_change(move |next, _, window, cx| on_change(&next, window, cx))
            })
            .group(CHECKBOX_GROUP)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(rem(TARGET))
            .when(live, |checkbox| checkbox.cursor_pointer())
            .child(ringed);
        match visible_label {
            Some(label) => label.row(checkbox).into_any_element(),
            None => checkbox.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_mark_draws_along_its_path_and_morphs_to_a_dash() {
        assert_eq!(partial_polyline(CHECK, 0.), vec![CHECK[0]]);
        assert_eq!(partial_polyline(CHECK, 1.), CHECK.to_vec());
        let half = partial_polyline(CHECK, 0.2);
        assert_eq!(half.len(), 2, "the short leg draws first");
        assert!(half[1].0 < CHECK[1].0);
        assert_eq!(partial_polyline(CHECK, f32::NAN), vec![CHECK[0]]);
        assert_eq!(partial_polyline(CHECK, 1.2), CHECK.to_vec());
        assert_eq!(mark_points(0.), CHECK);
        assert_eq!(mark_points(1.), DASH);
        assert_eq!(mark_points(2.), DASH, "a morph overshoot stays a dash");
    }

    #[test]
    fn checkbox_uses_m3_roles() {
        let c = color;
        let on = checkbox_paint(true, true, false);
        assert_eq!(on.container, c(ColorRole::PRIMARY));
        assert_eq!(on.mark, c(ColorRole::ON_PRIMARY));
        let off = checkbox_paint(false, true, false);
        assert_eq!(off.outline, c(ColorRole::ON_SURFACE_VARIANT));
        assert_eq!(off.outline_active, c(ColorRole::ON_SURFACE));
        let error = checkbox_paint(true, true, true);
        assert_eq!(error.container, c(ColorRole::ERROR));
        assert_eq!(error.mark, c(ColorRole::ON_ERROR));
        assert_eq!(
            checkbox_paint(false, true, true).outline,
            c(ColorRole::ERROR)
        );
        let disabled = checkbox_paint(true, false, true);
        assert_eq!(
            disabled.container,
            state::disabled(c(ColorRole::ON_SURFACE))
        );
        assert_eq!(disabled.mark, c(ColorRole::SURFACE));
        assert_eq!(disabled.hover.a, 0.);
        assert_eq!(
            (CONTAINER, CORNER, OUTLINE, STATE_LAYER, TARGET),
            (18., 2., 2., 40., 48.)
        );
    }

    struct Harness {
        state: CheckboxState,
        changes: Vec<CheckboxState>,
    }
    impl Render for Harness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            window.set_rem_size(px(14.));
            div().flex().items_start().child(
                div().debug_selector(|| "checkbox".into()).child(
                    MaterialCheckbox::new("box", "Accept")
                        .state(self.state)
                        .on_change(cx.listener(|this, next: &CheckboxState, _, cx| {
                            this.state = *next;
                            this.changes.push(*next);
                            cx.notify();
                        })),
                ),
            )
        }
    }

    use crate::components::test_util::draw;

    #[gpui::test]
    fn space_and_clicks_cycle_through_the_tri_state(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_reduce_motion(true);
        });
        let (view, cx) = cx.add_window_view(|_, _| Harness {
            state: CheckboxState::Indeterminate,
            changes: Vec::new(),
        });
        draw(cx);
        let target = cx.debug_bounds("checkbox").unwrap();
        assert_eq!(target.size.height, px(48.));
        assert_eq!(
            cx.debug_bounds("checkbox-container").unwrap().size,
            size(px(18.), px(18.))
        );
        cx.simulate_click(target.center(), Modifiers::default());
        draw(cx);
        view.read_with(cx, |h, _| {
            assert_eq!(h.changes, [CheckboxState::Checked], "mixed becomes checked")
        });
        // The click focused the checkbox; Space toggles it.
        let space = Keystroke::parse("space").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke: space });
        draw(cx);
        view.read_with(cx, |h, _| {
            assert_eq!(
                h.changes,
                [CheckboxState::Checked, CheckboxState::Unchecked]
            )
        });
    }

    struct LabeledHarness {
        position: LabelPosition,
        disabled: bool,
        changes: Vec<CheckboxState>,
    }
    impl Render for LabeledHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            window.set_rem_size(px(14.));
            div().flex().w(px(400.)).child(
                MaterialCheckbox::new("box", "Accept")
                    .show_label(true)
                    .label_position(self.position)
                    .required(true)
                    .disabled(self.disabled)
                    .on_change(cx.listener(|this, next: &CheckboxState, _, cx| {
                        this.changes.push(*next);
                        cx.notify();
                    })),
            )
        }
    }

    #[gpui::test]
    fn a_visible_label_activates_and_follows_its_position(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_reduce_motion(true);
        });
        let (view, cx) = cx.add_window_view(|_, _| LabeledHarness {
            position: LabelPosition::End,
            disabled: false,
            changes: Vec::new(),
        });
        draw(cx);
        let control = cx.debug_bounds("checkbox-container").unwrap();
        let text = cx.debug_bounds("control-label").unwrap();
        assert!(text.left() > control.right(), "the label follows at end");
        cx.simulate_click(text.center(), Modifiers::default());
        draw(cx);
        view.read_with(cx, |h, _| {
            assert_eq!(h.changes, [CheckboxState::Checked]);
        });
        view.update(cx, |view, cx| {
            view.position = LabelPosition::Start;
            view.disabled = true;
            cx.notify();
        });
        draw(cx);
        let control = cx.debug_bounds("checkbox-container").unwrap();
        let text = cx.debug_bounds("control-label").unwrap();
        assert!(text.right() < control.left(), "the label leads at start");
        cx.simulate_click(text.center(), Modifiers::default());
        draw(cx);
        view.read_with(cx, |h, _| {
            assert_eq!(h.changes.len(), 1, "a disabled label does not activate");
        });
    }

    #[gpui::test]
    fn a_mark_drawing_in_from_nothing_does_not_morph(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_base::init(cx);
            cx.set_reduce_motion(false);
        });
        let (view, cx) = cx.add_window_view(|_, _| Harness {
            state: CheckboxState::Indeterminate,
            changes: Vec::new(),
        });
        let settle = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(2));
            draw(cx);
            draw(cx);
        };
        let set = |state, cx: &mut VisualTestContext| {
            view.update(cx, |view, cx| {
                view.state = state;
                cx.notify();
            })
        };
        settle(cx);
        set(CheckboxState::Unchecked, cx);
        settle(cx);
        assert_eq!(MARK.with(|mark| mark.get()).0, 0., "retracted");
        set(CheckboxState::Checked, cx);
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(40));
        draw(cx);
        let (drawn, morph) = MARK.with(|mark| mark.get());
        assert!(drawn > 0. && drawn < 1., "mid-draw at {drawn}");
        assert_eq!(morph, 0., "the check draws in as a check");
        // A visible mark still morphs from the check to the dash.
        settle(cx);
        set(CheckboxState::Indeterminate, cx);
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(40));
        draw(cx);
        let (_, morph) = MARK.with(|mark| mark.get());
        assert!(morph > 0. && morph < 1., "morphing at {morph}");
    }

    /// The kit's `State=Pressed` checkboxes: the layer's role is the hover's,
    /// and the ripple the other one.
    #[test]
    fn a_press_layers_like_a_hover_and_ripples_the_other_way() {
        let (primary, on_surface) = (color(ColorRole::PRIMARY), color(ColorRole::ON_SURFACE));
        let clear = gpui::Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.,
        };
        let selected = checkbox_paint(true, true, false);
        assert_eq!(selected.press, state::layer(clear, primary, 0.10));
        assert_eq!(selected.ripple, on_surface);
        let unselected = checkbox_paint(false, true, false);
        assert_eq!(unselected.press, state::layer(clear, on_surface, 0.10));
        assert_eq!(unselected.ripple, primary);
        let error = color(ColorRole::ERROR);
        for selected in [false, true] {
            let paint = checkbox_paint(selected, true, true);
            assert_eq!(paint.press, state::layer(clear, error, 0.10));
            assert_eq!(paint.ripple, error);
        }
    }
}
