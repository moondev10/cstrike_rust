//! A skin: drawing of the panels' look around or in place of their own (not in the original;
//! docs/deviations.md "Plugins"). [`Ui::paint`](crate::Ui::paint) asks it before and after each
//! paint step of each panel — its background, its content, its border, after its children —
//! what it draws, and whether it draws a step in the control's place; the controls' behaviour,
//! layout and text stay their own. Without a skin every panel paints as the original's.

use crate::border::Border;
use crate::surface::{Color, Surface};
use crate::ui::PanelId;

/// A paint step of a panel, in the order [`Ui::paint`](crate::Ui::paint) runs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// `PaintBackground` (panel coordinates: the whole panel).
    Background,
    /// `Paint` (inside the panel's inset).
    Paint,
    /// `PaintBorder`, after the children.
    Border,
    /// `PostChildPaint`.
    PostChild,
}

/// A button's state, for a control that is one (buttons, menu items, check and radio buttons,
/// tabs, scroll bar and frame buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ControlState {
    /// The mouse is over it (`IsArmed`).
    pub armed: bool,
    /// Pressed (`IsDepressed`).
    pub depressed: bool,
    /// Selected or checked (`IsSelected`).
    pub selected: bool,
}

/// What a skin sees of a panel about to paint a step.
pub struct SkinPanel<'a> {
    pub id: PanelId,
    /// The control's class (`GetClassName`: `Button`, `Frame`, `TextEntry`, …).
    pub class: &'static str,
    pub name: &'a str,
    /// The parent and its class.
    pub parent: Option<PanelId>,
    pub parent_class: Option<&'static str>,
    pub size: (i32, i32),
    pub fg: Color,
    pub bg: Color,
    /// The scheme border it paints (its name says which: `ButtonBorder`, `FrameBorder`, …).
    pub border: Option<&'a Border>,
    /// A `Frame`, or a class built on one (dialogs).
    pub frame: bool,
    pub enabled: bool,
    /// It has the keyboard focus.
    pub focused: bool,
    /// The mouse is over it.
    pub hovered: bool,
    pub state: ControlState,
}

/// Draws around panels' steps, or in their place.
pub trait Skin {
    /// Before a panel's `step`, with the surface current for it: what the skin draws under the
    /// step, and whether it draws the step itself (the control's own is then left out).
    fn before(&mut self, _step: Step, _panel: &SkinPanel, _s: &mut dyn Surface) -> bool {
        false
    }

    /// After a panel's `step` (its own or the skin's): what the skin draws over it.
    fn after(&mut self, _step: Step, _panel: &SkinPanel, _s: &mut dyn Surface) {}
}
