//! The plugins' panels on the pause menu (not in the original, docs/deviations.md "Plugins"):
//! what a plugin asks for ([`PausePanel`]: sections of fields and buttons running console text
//! with the fields' values), which a plugin's own menu draws its way or, under
//! GameUI's own pause menu, [`PluginPanels`] draws as vgui2 controls: a column of boxes at the
//! screen's top right, a label per section, a row per field, the buttons side by side or, for a
//! list, one row each in a list panel that runs the row picked.

use std::any::Any;

use gs_vgui::controls::button::Button;
use gs_vgui::controls::combo_box::ComboBox;
use gs_vgui::controls::label::Label;
use gs_vgui::controls::list_panel::{ListPanel, with_list};
use gs_vgui::controls::scroll_bar::ScrollBar;
use gs_vgui::controls::text_entry::{TextEntry, with_te};
use gs_vgui::controls::toggle::{ToggleButton, ToggleKind, with_toggle};
use gs_vgui::{Color, Control, Msg, PanelId, Surface, Ui};

use crate::Shared;

/// A plugin's panel on the pause menu: its title and sections.
#[derive(Debug, Clone, PartialEq)]
pub struct PausePanel {
    pub title: String,
    pub sections: Vec<PanelSection>,
}

/// A section: its title, its fields, and its buttons (side by side; `list`: one under another,
/// a list of what to pick from).
#[derive(Debug, Clone, PartialEq)]
pub struct PanelSection {
    pub title: String,
    pub fields: Vec<PanelField>,
    pub buttons: Vec<PanelButton>,
    pub list: bool,
}

/// A field: typed (its placeholder), picked from options, or ticked (its label; `1` or `0`).
#[derive(Debug, Clone, PartialEq)]
pub enum PanelField {
    Text { placeholder: String },
    Choice { options: Vec<String> },
    Toggle { label: String },
}

/// A button: its label; the console text it runs, `{0}`, `{1}`… the section's fields' values
/// quoted ([`command`]); whether its section's typed fields empty after. Enter in a typed field
/// presses the section's first button.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelButton {
    pub label: String,
    pub command: String,
    pub clears: bool,
}

/// `template` with `{k}` the `k`th of `values` quoted (their quotes made single), none while a
/// value it takes is empty; `{k?}` the same, empty or not; `{k|j}` empty only while the `j`th
/// is `1` (a toggle ticked).
pub fn command(template: &str, values: &[String]) -> Option<String> {
    let mut text = template.to_owned();
    for (k, v) in values.iter().enumerate() {
        let v = v.trim();
        let quoted = format!("\"{}\"", v.replace('"', "'"));
        let optional = format!("{{{k}?}}");
        text = text.replace(&optional, &quoted);
        for (j, w) in values.iter().enumerate() {
            let unless = format!("{{{k}|{j}}}");
            if text.contains(&unless) {
                if v.is_empty() && w.trim() != "1" {
                    return None;
                }
                text = text.replace(&unless, &quoted);
            }
        }
        let slot = format!("{{{k}}}");
        if !text.contains(&slot) {
            continue;
        }
        if v.is_empty() {
            return None;
        }
        text = text.replace(&slot, &quoted);
    }
    Some(text)
}

/// The same panels but for their options (what a drop-down offers): drawn again only when not.
pub fn same_shape(a: &[PausePanel], b: &[PausePanel]) -> bool {
    let field = |x: &PanelField, y: &PanelField| match (x, y) {
        (PanelField::Text { placeholder: p }, PanelField::Text { placeholder: q }) => p == q,
        (PanelField::Choice { .. }, PanelField::Choice { .. }) => true,
        (PanelField::Toggle { label: p }, PanelField::Toggle { label: q }) => p == q,
        _ => false,
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.title == y.title
                && x.sections.len() == y.sections.len()
                && x.sections.iter().zip(&y.sections).all(|(s, t)| {
                    s.title == t.title && s.list == t.list && s.buttons == t.buttons && s.fields.len() == t.fields.len() && s.fields.iter().zip(&t.fields).all(|(f, g)| field(f, g))
                })
        })
}

/// The column's width, a row's height, the gaps, a list's rows, the scroll bar's width
/// (proportional units).
const WIDTH: i32 = 220;
const ROW: i32 = 13;
const GAP: i32 = 2;
const PAD: i32 = 5;
const MARGIN: i32 = 8;
const LIST_ROWS: i32 = 8;
const BAR: i32 = 6;
/// A box's fill (dark boxes).
const BOX: Color = Color([13, 16, 21, 232]);

/// A section's controls: its fields (each with what it is) and its list (its buttons signal
/// their place in their command).
struct Built {
    at: (usize, usize),
    fields: Vec<(PanelId, Kind)>,
    list: Option<PanelId>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Choice,
    Toggle,
}

/// The panels as vgui2 controls under GameUI's pause menu: a column at most the screen's
/// height (the content scrolls in it, by its bar or the wheel), what they were built from,
/// each section's controls.
pub struct PluginPanels {
    host: Shared,
    built: Vec<PausePanel>,
    sections: Vec<Built>,
    content: Option<PanelId>,
    bar: Option<PanelId>,
    /// The screen it was placed on.
    screen: (i32, i32),
}

/// The column's content: the controls, over each panel's dark box.
struct Content {
    boxes: Vec<(i32, i32, i32, i32)>,
}

impl Control for Content {
    fn class(&self) -> &'static str {
        "PluginPanelsContent"
    }

    fn paint_background(&mut self, _ui: &mut Ui, _me: PanelId, s: &mut dyn Surface) {
        s.draw_set_color(BOX);
        for &(x, y, w, h) in &self.boxes {
            s.draw_filled_rect(x, y, x + w, y + h);
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl PluginPanels {
    /// `panels` built under `parent` at the screen's top right; its buttons and lists signal it.
    pub fn create(ui: &mut Ui, parent: PanelId, host: &Shared, panels: &[PausePanel], s: &mut dyn Surface) -> PanelId {
        let me = ui.create(Some(parent), "PluginPanels", Box::new(PluginPanels { host: host.clone(), built: panels.to_vec(), sections: Vec::new(), content: None, bar: None, screen: s.screen_size() }));
        ui.set_proportional(me, true);
        // Its parent (the background panel) takes no input; the controls made under it take
        // their parent's.
        ui.set_mouse_input_enabled(me, true);
        ui.set_keyboard_input_enabled(me, true);
        if let Some(n) = ui.node_mut(me) {
            n.paint_background_enabled = false;
            n.paint_border_enabled = false;
        }
        let content = ui.create(Some(me), "PluginPanelsContent", Box::new(Content { boxes: Vec::new() }));
        if let Some(n) = ui.node_mut(content) {
            n.paint_background_enabled = true;
            n.paint_border_enabled = false;
        }
        let (sw, sh) = s.screen_size();
        let px = |v: i32| ui.psv(me, v);
        let (width, row, gap, pad, margin, bar_w) = (px(WIDTH), px(ROW), px(GAP), px(PAD), px(MARGIN), px(BAR));
        let inner = width - 2 * pad;
        let label = |ui: &mut Ui, name: &str, text: &str| {
            let id = Label::create(ui, Some(content), name, text);
            if let Some(n) = ui.node_mut(id) {
                n.paint_background_enabled = false;
            }
            id
        };
        let mut sections = Vec::new();
        let mut boxes = Vec::new();
        let mut y = 0;
        for (p, panel) in panels.iter().enumerate() {
            let top = y;
            y += pad;
            let title = label(ui, "PanelTitle", &panel.title);
            ui.set_bounds(title, pad, y, inner, row);
            y += row + gap;
            for (k, section) in panel.sections.iter().enumerate() {
                if !section.title.is_empty() {
                    let title = label(ui, "SectionTitle", &section.title);
                    ui.set_bounds(title, pad, y, inner, row);
                    y += row;
                }
                let mut fields = Vec::new();
                for (f, field) in section.fields.iter().enumerate() {
                    let name = format!("Field{p}_{k}_{f}");
                    let (id, kind) = match field {
                        PanelField::Text { placeholder } => {
                            let caption = label(ui, "FieldCaption", placeholder);
                            ui.set_bounds(caption, pad, y, inner * 2 / 5, row);
                            let entry = TextEntry::create(ui, Some(content), &name);
                            ui.set_bounds(entry, pad + inner * 2 / 5, y, inner - inner * 2 / 5, row);
                            (entry, Kind::Text)
                        }
                        PanelField::Choice { options } => {
                            let combo = ComboBox::create(ui, Some(content), &name, 12, false);
                            for o in options {
                                ComboBox::add_item(ui, combo, o, None);
                            }
                            if !options.is_empty() {
                                ComboBox::activate_item_by_row(ui, combo, 0, s);
                            }
                            ui.set_bounds(combo, pad, y, inner, row);
                            (combo, Kind::Choice)
                        }
                        PanelField::Toggle { label } => {
                            let check = ToggleButton::create(ui, Some(content), &name, label, ToggleKind::Check);
                            ui.set_bounds(check, pad, y, inner, row);
                            (check, Kind::Toggle)
                        }
                    };
                    fields.push((id, kind));
                    y += row + gap;
                }
                let index = sections.len();
                let list = if section.list {
                    let list = ListPanel::create(ui, Some(content), &format!("List{p}_{k}"));
                    ui.add_action_signal_target(list, me);
                    with_list(ui, list, |l, ui| {
                        l.add_column_header(ui, list, 0, "name", "", inner, 0);
                        for (b, button) in section.buttons.iter().enumerate() {
                            l.add_item(ui, list, &Msg::new("item").str("name", &button.label), b as u32, false, false);
                        }
                    });
                    let h = row * (LIST_ROWS + 1);
                    ui.set_bounds(list, pad, y, inner, h);
                    y += h + gap;
                    Some(list)
                } else {
                    let n = section.buttons.len() as i32;
                    if n > 0 {
                        let each = (inner - gap * (n - 1)) / n;
                        for (b, button) in section.buttons.iter().enumerate() {
                            let id = Button::create(ui, Some(content), &format!("Button{p}_{k}_{b}"), &button.label, Some(&format!("plugin:{index}:{b}")));
                            ui.add_action_signal_target(id, me);
                            ui.set_bounds(id, pad + b as i32 * (each + gap), y, each, row);
                        }
                        y += row + gap;
                    }
                    None
                };
                sections.push(Built { at: (p, k), fields, list });
                y += gap;
            }
            y += pad;
            boxes.push((0, top, width, y - top));
            y += gap;
        }
        // The column no taller than the screen below its top; the content scrolls in it.
        let height = y.max(1);
        let view = height.min(sh - 2 * margin).max(1);
        ui.set_bounds(me, sw - width - bar_w - margin, margin, width + bar_w, view);
        ui.set_bounds(content, 0, 0, width, height);
        let bar = (height > view).then(|| {
            let bar = ScrollBar::create(ui, Some(me), "PluginPanelsBar", true);
            ui.add_action_signal_target(bar, me);
            ui.set_bounds(bar, width, 0, bar_w, view);
            ScrollBar::set_range(ui, bar, 0, height);
            ScrollBar::set_range_window(ui, bar, view);
            ScrollBar::set_button_pressed_scroll_value(ui, bar, row);
            ScrollBar::set_value(ui, bar, 0);
            bar
        });
        if let Some(c) = ui.ctrl::<Content>(content) {
            c.boxes = boxes;
        }
        if let Some(c) = ui.ctrl::<PluginPanels>(me) {
            c.sections = sections;
            c.content = Some(content);
            c.bar = bar;
        }
        me
    }

    /// What it was built from, and on what screen.
    pub fn built(&self) -> (&[PausePanel], (i32, i32)) {
        (&self.built, self.screen)
    }

    /// `panels` of the same shape: each drop-down's options as they are now, its pick kept by
    /// its text where it is still there.
    pub fn update(ui: &mut Ui, me: PanelId, panels: &[PausePanel], s: &mut dyn Surface) {
        let Some(sections) = ui.ctrl::<PluginPanels>(me).map(|c| c.sections.iter().map(|b| (b.at, b.fields.clone())).collect::<Vec<_>>()) else { return };
        let was = ui.ctrl::<PluginPanels>(me).map(|c| c.built.clone()).unwrap_or_default();
        for ((p, k), fields) in sections {
            let (Some(now), Some(then)) = (panels.get(p).and_then(|x| x.sections.get(k)), was.get(p).and_then(|x| x.sections.get(k))) else { continue };
            for (f, &(id, kind)) in fields.iter().enumerate() {
                let (Some(PanelField::Choice { options }), Some(PanelField::Choice { options: old })) = (now.fields.get(f), then.fields.get(f)) else { continue };
                if kind != Kind::Choice || options == old {
                    continue;
                }
                let picked = ComboBox::text(ui, id);
                ComboBox::delete_all_items(ui, id);
                for o in options {
                    ComboBox::add_item(ui, id, o, None);
                }
                let row = options.iter().position(|o| *o == picked).unwrap_or(0) as i32;
                if !options.is_empty() {
                    ComboBox::activate_item_by_row(ui, id, row, s);
                }
            }
        }
        if let Some(c) = ui.ctrl::<PluginPanels>(me) {
            c.built = panels.to_vec();
        }
    }

    /// Section `index`'s fields' values: a typed field's text, a drop-down's pick, a tick's
    /// `1` or `0`.
    fn values(&self, ui: &mut Ui, index: usize) -> Vec<String> {
        let Some(section) = self.sections.get(index) else { return Vec::new() };
        section
            .fields
            .iter()
            .map(|&(id, kind)| match kind {
                Kind::Text => with_te(ui, id, |te, _| te.text()).unwrap_or_default(),
                Kind::Choice => ComboBox::text(ui, id),
                Kind::Toggle => if with_toggle(ui, id, |t, _| t.is_selected()).unwrap_or(false) { "1" } else { "0" }.to_owned(),
            })
            .collect()
    }

    /// Button `b` of section `index` pressed: its console text run (none while a value it
    /// takes is empty), the section's typed fields emptied when it says so.
    fn press(&mut self, ui: &mut Ui, index: usize, b: usize, s: &mut dyn Surface) {
        let Some(&(p, k)) = self.sections.get(index).map(|x| &x.at) else { return };
        let Some(button) = self.built.get(p).and_then(|x| x.sections.get(k)).and_then(|x| x.buttons.get(b)).cloned() else { return };
        let values = self.values(ui, index);
        let Some(text) = command(&button.command, &values) else { return };
        self.host.borrow_mut().client_cmd(&text);
        if button.clears {
            let typed: Vec<PanelId> = self.sections.get(index).map(|x| x.fields.iter().filter(|(_, kind)| *kind == Kind::Text).map(|(id, _)| *id).collect()).unwrap_or_default();
            for id in typed {
                with_te(ui, id, |te, ui| te.set_text(ui, id, "", s));
            }
        }
    }
}

impl Control for PluginPanels {
    fn class(&self) -> &'static str {
        "PluginPanels"
    }

    /// A button (`plugin:<section>:<button>`), or a list's row picked: what it runs; the bar
    /// moved or the wheel turned over the column: the content scrolled.
    fn on_message(&mut self, ui: &mut Ui, _me: PanelId, msg: &Msg, _from: Option<PanelId>, s: &mut dyn Surface) -> bool {
        if msg.is("Command") {
            let command = msg.get_str("command");
            let Some(rest) = command.strip_prefix("plugin:") else { return false };
            let mut parts = rest.split(':').map(|n| n.parse::<usize>().ok());
            if let (Some(Some(index)), Some(Some(b))) = (parts.next(), parts.next()) {
                self.press(ui, index, b, s);
            }
            return true;
        }
        if msg.is("ItemSelected") {
            let Some(list) = msg.get_panel("panel") else { return false };
            let Some(index) = self.sections.iter().position(|x| x.list == Some(list)) else { return false };
            let picked = with_list(ui, list, |l, _| (l.selected_items_count() > 0).then(|| l.item_user_data(l.selected_item(0)))).flatten();
            with_list(ui, list, |l, _| l.clear_selected_items());
            if let Some(b) = picked {
                self.press(ui, index, b as usize, s);
            }
            return true;
        }
        if msg.is("ScrollBarSliderMoved") {
            if let Some(content) = self.content {
                ui.set_pos(content, 0, -msg.get_int("position"));
            }
            return true;
        }
        if msg.is("MouseWheeled") {
            if let Some(bar) = self.bar {
                let step = ui.psv(bar, ROW) * 3;
                let v = ScrollBar::value(ui, bar);
                ScrollBar::set_value(ui, bar, v - msg.get_int("delta") * step);
            }
            return true;
        }
        false
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_quotes_the_values_it_takes_and_runs_none_while_one_is_empty() {
        let values = ["Zoë".to_owned(), "say \"hi\"".to_owned(), String::new()];
        assert_eq!(command("tell {0} {1}", &values).as_deref(), Some("tell \"Zoë\" \"say 'hi'\""));
        assert_eq!(command("kick {0}", &values).as_deref(), Some("kick \"Zoë\""), "the empty field it does not take");
        assert_eq!(command("add {2}", &values), None);
        assert_eq!(command("new {2?} {0}", &values).as_deref(), Some("new \"\" \"Zoë\""), "an empty value it may take");
        let ticked = ["".to_owned(), "1".to_owned(), "0".to_owned()];
        assert_eq!(command("add {0|1}", &ticked).as_deref(), Some("add \"\""), "empty while ticked");
        assert_eq!(command("add {0|2}", &ticked), None, "empty and not ticked");
    }
}
