//! `CHudMessage` (docs/re/client-hud.md §6.1, §5.16): titles.txt messages from `HudText`,
//! `HudTextPro` and `HudTextArgs` in 16 slots with the fade / flicker / scan-out effects, and the
//! `GameTitle` logo.

use std::collections::HashSet;

use gs_draw::FontId;
use gs_draw::titles::TextMessage;

use super::chat::construct;
use super::{Hud, HudEngine, MsgReader, clear};

const SLOTS: usize = 16;

/// `HudText` draws with `Legacy_CreditsFont`, the others with `CreditsFont`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Font {
    Legacy,
    Credits,
}

/// What a slot shows. The original keeps a pointer to the `client_textmessage_t`: a titles
/// entry is read as it is at each draw, so an engine slot (`__NETMESSAGE__1..4`) that a newer
/// `TE_TEXTMESSAGE` rewrote shows the newer message in the older one's place. A director's or a
/// missing name's message is the slot's own.
#[derive(Debug, Clone, PartialEq)]
enum Source {
    Title(String),
    Own(TextMessage),
}

#[derive(Debug, Clone)]
struct Slot {
    source: Source,
    /// `HudTextArgs`' arguments.
    args: Vec<String>,
    start: f32,
    font: Font,
    /// In the hint style.
    hint: bool,
    /// Its message and text as last read ([`Messages::refresh`]).
    msg: TextMessage,
    text: Option<String>,
    /// Where it was last laid out clear of the engine's HUD ([`clear::lay_out`]): kept there
    /// while it lasts.
    placed: Option<clear::Placed>,
}

#[derive(Default)]
pub(super) struct Messages {
    slots: [Option<Slot>; SLOTS],
    /// `m_parms.time`: the HUD time of the last draw (level-transition fix-up).
    last_time: f32,
    /// Titles entries a hint rewrote: the original changes the shared `client_textmessage_t`,
    /// so later uses of the entry keep the hint style.
    hinted: HashSet<String>,
    /// `GameTitle`: the `GAMETITLE` entry and when it started.
    game_title: Option<(TextMessage, f32)>,
    title_half: Option<usize>,
    title_life: Option<usize>,
    /// When a dropped message was last said in the log (once per 10 s at most).
    full_said: f32,
}

/// `XPosition`: -1 centres the line, negative aligns the block right, else a screen fraction;
/// clamped on screen.
fn x_position(x: f32, width: i32, total_width: i32, screen_w: i32) -> i32 {
    let pos = if x == -1.0 {
        (screen_w - width) / 2
    } else if x < 0.0 {
        ((1.0 + x) * screen_w as f32) as i32 - total_width
    } else {
        (x * screen_w as f32) as i32
    };
    if pos + width > screen_w { screen_w - width } else { pos.max(0) }
}

/// `YPosition`: like [`x_position`] over the block height.
fn y_position(y: f32, height: i32, screen_h: i32) -> i32 {
    let pos = if y == -1.0 {
        ((screen_h - height) as f32 * 0.5) as i32
    } else if y < 0.0 {
        ((1.0 + y) * screen_h as f32) as i32 - height
    } else {
        (y * screen_h as f32) as i32
    };
    if pos + height > screen_h { screen_h - height } else { pos.max(0) }
}

/// `FadeBlend` of the game title: 0..1.
fn fade_blend(fadein: f32, fadeout: f32, hold: f32, t: f32) -> f32 {
    if t < 0.0 {
        0.0
    } else if t < fadein {
        1.0 - (fadein - t) / fadein
    } else if t > fadein + hold {
        if fadeout > 0.0 { 1.0 - (t - fadein - hold) / fadeout } else { 0.0 }
    } else {
        1.0
    }
}

/// The hint style a `#name` hint message gives its titles entry.
fn hint_style(msg: &mut TextMessage, name: &str) {
    msg.effect = 2;
    msg.color1 = [40, 255, 40, 200];
    msg.color2 = [0, 255, 0, 200];
    msg.x = -1.0;
    msg.y = 0.7;
    msg.fadein = 0.01;
    msg.fadeout = 0.7;
    msg.fxtime = 0.07;
    msg.holdtime = if name.eq_ignore_ascii_case("Spec_Duck") { 6.0 } else { ((msg.message.len() / 25) as f32).max(1.0) };
}

impl Messages {
    pub(super) fn vid_init(&mut self, hud: &Hud) {
        self.title_half = hud.sprite_index("title_half");
        self.title_life = hud.sprite_index("title_life");
    }

    /// `CHudMessage::Reset` (every `ResetHUD`): no message in any slot, no game title.
    pub(super) fn reset(&mut self) {
        self.slots = Default::default();
        self.game_title = None;
    }

    /// A slot for a new message: the first free one. With every slot taken, where the original
    /// drops the message, the oldest slot of a message that holds others, which show its text
    /// as it does (not in the original: a server resending a message held for minutes on one
    /// channel fills every slot with it, and nothing else would show until they ran out).
    /// `None` when each slot holds a message of its own, said in the log (once per 10 s at most)
    /// with what holds them.
    fn free_slot(&mut self, now: f32) -> Option<usize> {
        if let Some(free) = self.slots.iter().position(Option::is_none) {
            return Some(free);
        }
        let same = |a: &Slot, b: &Slot| a.source == b.source && a.args == b.args;
        let oldest_copy = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(k, s)| s.as_ref().map(|s| (k, s)))
            .filter(|(_, s)| self.slots.iter().flatten().filter(|o| same(o, s)).count() > 1)
            .min_by(|a, b| a.1.start.total_cmp(&b.1.start))
            .map(|(k, _)| k);
        if let Some(k) = oldest_copy {
            self.slots[k] = None;
            return Some(k);
        }
        if (now - self.full_said).abs() >= 10.0 {
            let held: Vec<String> = self.slots.iter().flatten().map(|s| format!("{:.2}..{:.2} {:?}", s.start, end(s), s.msg.message.chars().take(24).collect::<String>())).collect();
            log::warn!("HUD message dropped at {now:.2}: every slot taken: {}", held.join(" | "));
            self.full_said = now;
        }
        None
    }

    /// `HudText`, `HudTextPro`, `HudTextArgs`, `GameTitle`; `false` for other messages.
    pub(super) fn msg(&mut self, name: &str, r: &mut MsgReader, now: f32, eng: &mut dyn HudEngine) -> bool {
        match name {
            "HudText" | "HudTextPro" => {
                let text = r.string();
                let hint = r.byte() != 0;
                let font = if name == "HudText" { Font::Legacy } else { Font::Credits };
                self.add(&text, hint, font, &[], now, eng);
            }
            "HudTextArgs" => {
                let text = r.string();
                let hint = r.byte() != 0;
                let count = r.byte().clamp(0, 4);
                let args: Vec<String> = (0..count).map(|_| r.string().chars().take(63).collect()).collect();
                self.add(&text, hint, Font::Credits, &args, now, eng);
            }
            "GameTitle" => {
                if let Some(t) = eng.text_message("GAMETITLE") {
                    self.game_title = Some((t, now));
                }
            }
            _ => return false,
        }
        true
    }

    /// `CHudMessage::MessageAdd` into the first free slot. A name missing from titles.txt is
    /// shown as a plain scan-out message (the HLSDK `g_pCustomMessage`).
    fn add(&mut self, name: &str, hint: bool, font: Font, args: &[String], now: f32, eng: &mut dyn HudEngine) {
        if self.free_slot(now).is_none() {
            return;
        }
        let key = name.strip_prefix('#').unwrap_or(name);
        let mut hinted = false;
        let source = match eng.text_message(key) {
            Some(_) => {
                if (hint && name.starts_with('#')) || self.hinted.contains(key) {
                    self.hinted.insert(key.to_owned());
                    hinted = true;
                }
                Source::Title(key.to_owned())
            }
            None => Source::Own(TextMessage {
                effect: 2,
                color1: [100, 100, 100, 100],
                color2: [240, 110, 0, 0],
                x: -1.0,
                y: 0.7,
                fadein: 0.01,
                fadeout: 1.5,
                fxtime: 0.25,
                holdtime: 5.0,
                name: "Custom".to_owned(),
                message: name.to_owned(),
            }),
        };
        self.insert(source, font, args, hinted, now, eng);
    }

    /// `CHudMessage::MessageAdd(client_textmessage_t*)` (director messages, the duck hint).
    pub(super) fn add_message(&mut self, msg: TextMessage, now: f32, eng: &mut dyn HudEngine) {
        self.insert(Source::Own(msg), Font::Credits, &[], false, now, eng);
    }

    /// The newest hint's text while it shows (as last drawn).
    pub(super) fn hint(&self, now: f32) -> Option<String> {
        self.slots.iter().flatten().filter(|s| s.hint && s.start <= now && now <= end(s)).max_by(|a, b| a.start.total_cmp(&b.start)).and_then(|s| s.text.clone())
    }

    /// Slot `s`'s message read as it is now into its copy, with its text (localised, args
    /// filled in; `None` when a `#` key is missing); `false` when its titles entry is gone.
    fn refresh(&self, s: &mut Slot, eng: &mut dyn HudEngine) -> bool {
        let mut msg = match &s.source {
            Source::Title(key) => {
                let Some(mut m) = eng.text_message(key) else { return false };
                if self.hinted.contains(key) {
                    hint_style(&mut m, key);
                }
                m
            }
            Source::Own(m) => m.clone(),
        };
        msg.message = msg.message.chars().take(255).collect();
        s.text = text_of(&msg, &s.args, eng);
        s.msg = msg;
        true
    }

    /// The shared tail of `MessageAdd`: a free slot ([`Messages::free_slot`]), whatever the
    /// other slots show. The original keeps no one-per-text or one-per-position rule (the
    /// HLSDK's): a plugin that resends a message many times a second piles up slots of it, which
    /// overlap, each timed from its own start, so it shows steadily however often another
    /// message comes between.
    fn insert(&mut self, source: Source, font: Font, args: &[String], hint: bool, now: f32, eng: &mut dyn HudEngine) {
        let Some(free) = self.free_slot(now) else { return };
        let mut slot = Slot { source, args: args.to_vec(), start: now, font, hint, msg: TextMessage::default(), text: None, placed: None };
        if !self.refresh(&mut slot, eng) {
            return;
        }
        // MessageDrawScan's lookup of a `#` key that is missing.
        if slot.text.is_none() {
            let token = slot.msg.message.trim_end_matches(['\r', '\n']);
            eng.console_print(&format!("ERROR: Missing {token} from the czero_english.txt file!\n"));
        }
        self.slots[free] = Some(slot);
    }

    pub(super) fn draw(&mut self, hud: &Hud, eng: &mut dyn HudEngine) {
        let now = hud.time;
        if let Some((title, start)) = &mut self.game_title {
            *start = start.min(now);
            let t = now - *start;
            if t > title.fadein + title.holdtime + title.fadeout {
                self.game_title = None;
            } else if let (Some(half), Some(life)) = (self.title_half, self.title_life) {
                let b = fade_blend(title.fadein, title.fadeout, title.holdtime, t);
                let screen = eng.screen();
                let (hw, hh) = hud.sprite_size(half);
                let full = hw + hud.sprite_size(life).0;
                let x = x_position(title.x, full, full, screen.width as i32);
                let y = y_position(title.y, hh, screen.height as i32);
                let c = [0, 1, 2].map(|i| (b * f32::from(title.color1[i])) as i32);
                hud.draw_sprite(screen, half, x, y, c);
                hud.draw_sprite(screen, life, x + hw, y, c);
            }
        }
        for s in self.slots.iter_mut().flatten() {
            if s.start > now || s.start == 1.0 {
                s.start = now + self.last_time - s.start + 0.2;
            }
        }
        let hints_replaced = eng.replaces(super::HudElement::Hints);
        // The slots shown, each with its font, block and where it was laid out.
        let mut shown: Vec<(usize, FontId)> = Vec::new();
        let mut blocks: Vec<[i32; 4]> = Vec::new();
        let mut kept: Vec<Option<clear::Placed>> = Vec::new();
        for k in 0..SLOTS {
            let Some(mut s) = self.slots[k].take() else { continue };
            if !self.refresh(&mut s, eng) || now > end(&s) {
                continue;
            }
            if !(s.hint && hints_replaced)
                && let Some(text) = &s.text
            {
                let font = match s.font {
                    Font::Legacy => font_or_credits(eng, "Legacy_CreditsFont"),
                    Font::Credits => eng.screen().font("CreditsFont"),
                };
                blocks.push(block(&s.msg, text, font, eng));
                kept.push(s.placed);
                shown.push((k, font));
            }
            self.slots[k] = Some(s);
        }
        // Where the server put them; those crossing what the engine draws in place of the
        // original's elements moved clear of it and of each other, and kept there.
        let screen = eng.screen();
        let size = (screen.width as i32, screen.height as i32);
        let moves = clear::lay_out(&blocks, &kept, &eng.text_boxes(), size);
        for ((&(k, font), shift), placed) in shown.iter().zip(moves).zip(blocks) {
            if let Some(s) = &mut self.slots[k] {
                s.placed = Some((placed, shift));
                if let Some(text) = &s.text {
                    draw_scan(&s.msg, text, now - s.start, font, shift, hud, eng);
                }
            }
        }
        self.last_time = now;
    }
}

/// `MessageDrawScan`'s text of `msg`: a `#` key through the VGUI2 localisation (`None` when it
/// is missing), `args` filled in by position.
fn text_of(msg: &TextMessage, args: &[String], eng: &mut dyn HudEngine) -> Option<String> {
    let text = if msg.message.starts_with('#') {
        eng.screen().localize.find(msg.message.trim_end_matches(['\r', '\n']))?.to_owned()
    } else {
        msg.message.clone()
    };
    Some(if args.is_empty() { text } else { construct(&text, args) })
}

/// When slot `s`'s effect ends (its message and text as last read).
fn end(s: &Slot) -> f32 {
    let m = &s.msg;
    let len = s.text.as_ref().map_or(0, |t| t.chars().count()) as f32;
    match m.effect {
        0 | 1 => s.start + m.fadein + m.fadeout + m.holdtime,
        2 => s.start + m.fadein * len + m.fadeout + m.holdtime,
        _ => 0.0,
    }
}

/// A scheme font, `CreditsFont` when the scheme lacks it.
fn font_or_credits(eng: &mut dyn HudEngine, name: &str) -> FontId {
    let screen = eng.screen();
    let font = screen.font(name);
    if screen.font_tall(font) > 0 { font } else { screen.font("CreditsFont") }
}

/// The block (`x y w h`) `text` of message `m` takes in `font`, its lines placed per the entry's
/// x/y as [`draw_scan`] places them.
fn block(m: &TextMessage, text: &str, font: FontId, eng: &mut dyn HudEngine) -> [i32; 4] {
    let screen = eng.screen();
    let (sw, sh) = (screen.width as i32, screen.height as i32);
    let tall = screen.font_tall(font);
    let widths: Vec<i32> = text.split('\n').map(|l| l.chars().map(|c| screen.char_width(font, c)).sum()).collect();
    let total_width = widths.iter().copied().max().unwrap_or(0);
    let height = widths.len() as i32 * tall;
    let left = widths.iter().map(|&w| x_position(m.x, w, total_width, sw)).min().unwrap_or(0);
    [left, y_position(m.y, height, sh), total_width, height]
}

/// `MessageDrawScan` + `MessageScanStart` / `MessageScanNextChar`: lines positioned per the
/// entry's x/y, where the server put them (moved by `shift` clear of the engine's HUD, [`clear`]),
/// each character coloured by the effect and drawn additively.
fn draw_scan(m: &TextMessage, text: &str, time: f32, font: FontId, shift: [i32; 2], hud: &Hud, eng: &mut dyn HudEngine) {
    let screen = eng.screen();
    let (sw, sh) = (screen.width as i32, screen.height as i32);
    let tall = screen.font_tall(font);
    let lines: Vec<&str> = text.split('\n').collect();
    let widths: Vec<i32> = lines.iter().map(|l| l.chars().map(|c| screen.char_width(font, c)).sum()).collect();
    let total_width = widths.iter().copied().max().unwrap_or(0);
    let length = text.chars().count() as f32;
    let mut y = y_position(m.y, lines.len() as i32 * tall, sh) + shift[1];
    // MessageScanStart.
    let (fade_time, fade_blend, flicker) = match m.effect {
        0 | 1 => {
            let fade_time = m.fadein + m.holdtime;
            let blend = if time < m.fadein {
                ((m.fadein - time) * (1.0 / m.fadein) * 255.0) as i32
            } else if time > fade_time {
                if m.fadeout > 0.0 { ((time - fade_time) / m.fadeout * 255.0) as i32 } else { 255 }
            } else {
                0
            };
            (fade_time, blend, m.effect == 1 && hud.rand() % 100 < 10)
        }
        _ => {
            let fade_time = m.fadein * length + m.holdtime;
            let blend = if time > fade_time && m.fadeout > 0.0 { ((time - fade_time) / m.fadeout * 255.0) as i32 } else { 0 };
            (fade_time, blend, false)
        }
    };
    let src = [m.color1[0], m.color1[1], m.color1[2]].map(i32::from);
    let fx = [m.color2[0], m.color2[1], m.color2[2]].map(i32::from);
    let mut char_time = 0.0;
    for (line, width) in lines.iter().zip(&widths) {
        let mut x = x_position(m.x, *width, total_width, sw) + shift[0];
        for ch in line.chars() {
            let next = x + screen.char_width(font, ch);
            // MessageScanNextChar.
            let (mut s, mut dest, mut blend) = (src, [0; 3], 0);
            match m.effect {
                0 | 1 => blend = fade_blend,
                2 => {
                    char_time += m.fadein;
                    if char_time > time {
                        s = [0; 3];
                    } else {
                        let delta = time - char_time;
                        if time > fade_time {
                            blend = fade_blend;
                        } else if delta <= m.fxtime {
                            dest = fx;
                            blend = 255 - (delta * (1.0 / m.fxtime) * 255.0 + 0.5) as i32;
                        }
                    }
                }
                _ => {}
            }
            let blend = blend.clamp(0, 255);
            let c = [0, 1, 2].map(|i| (s[i] * (255 - blend) + dest[i] * blend) >> 8);
            let on_screen = x >= 0 && y >= 0 && next <= sw;
            if flicker && on_screen {
                screen.vgui2_draw_character_add(x, y, ch, fx[0], fx[1], fx[2], font);
            }
            if on_screen {
                screen.vgui2_draw_character_add(x, y, ch, c[0], c[1], c[2], font);
            }
            x = next;
        }
        y += tall;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_centre_align_and_clamp() {
        assert_eq!(x_position(-1.0, 100, 200, 640), 270);
        // Negative x right-aligns the whole block.
        assert_eq!(x_position(-0.1, 100, 200, 640), 376);
        assert_eq!(x_position(0.95, 100, 100, 640), 540);
        assert_eq!(y_position(-1.0, 40, 480), 220);
        assert_eq!(y_position(0.7, 40, 480), 336);
        assert_eq!(y_position(-0.05, 40, 480), 416);
    }

    #[test]
    fn every_message_takes_a_slot_of_its_own_and_a_channel_s_slots_show_its_newest_text() {
        let mut eng = super::super::tests::Engine::new();
        let set = |eng: &mut super::super::tests::Engine, name: &str, text: &str| {
            eng.titles.insert(name.to_owned(), TextMessage { message: text.to_owned(), x: 0.75, y: 0.15, holdtime: 1.0, ..TextMessage::default() });
        };
        let mut m = Messages::default();
        set(&mut eng, "__NETMESSAGE__1", "Spectators: 1");
        m.add("__NETMESSAGE__1", false, Font::Legacy, &[], 1.0, &mut eng);
        // Another channel's message in the same place, then the first channel's again, changed.
        set(&mut eng, "__NETMESSAGE__2", "\t\n\n");
        m.add("__NETMESSAGE__2", false, Font::Legacy, &[], 1.1, &mut eng);
        set(&mut eng, "__NETMESSAGE__1", "Spectators: 2");
        m.add("__NETMESSAGE__1", false, Font::Legacy, &[], 1.2, &mut eng);
        let mut slots = m.slots.clone();
        let shown: Vec<(String, f32)> = slots.iter_mut().flatten().filter_map(|s| m.refresh(s, &mut eng).then(|| (s.text.clone().unwrap_or_default(), s.start))).collect();
        assert_eq!(
            shown,
            [("Spectators: 2".to_owned(), 1.0), ("\t\n\n".to_owned(), 1.1), ("Spectators: 2".to_owned(), 1.2)],
            "the first slot stays, timed from its own start, showing the channel's newest text"
        );
    }

    #[test]
    fn a_message_resent_with_a_long_hold_leaves_room_for_the_others() {
        let mut eng = super::super::tests::Engine::new();
        let set = |eng: &mut super::super::tests::Engine, name: &str, text: &str, hold: f32| {
            eng.titles.insert(name.to_owned(), TextMessage { message: text.to_owned(), x: 0.02, y: 0.2, holdtime: hold, ..TextMessage::default() });
        };
        let mut m = Messages::default();
        set(&mut eng, "__NETMESSAGE__1", "No admins online", 255.0);
        for k in 0..SLOTS + 4 {
            m.add("__NETMESSAGE__1", false, Font::Legacy, &[], 1.0 + k as f32, &mut eng);
        }
        set(&mut eng, "__NETMESSAGE__2", "Spectators: 2", 1.0);
        m.add("__NETMESSAGE__2", false, Font::Legacy, &[], 30.0, &mut eng);
        let mut slots = m.slots.clone();
        let texts: Vec<String> = slots.iter_mut().flatten().filter_map(|s| m.refresh(s, &mut eng).then(|| s.text.clone().unwrap_or_default())).collect();
        assert!(texts.iter().any(|t| t == "Spectators: 2"), "the other channel shows: {texts:?}");
        assert!(texts.iter().any(|t| t == "No admins online"), "and the resent one still does");
        assert_eq!(texts.len(), SLOTS);
    }
}
