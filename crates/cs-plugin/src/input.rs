//! Input as a plugin sees it: every window event before the engine reads it, with where the
//! cursor is and the chat line being typed.

/// What the engine knows at an input event, for a plugin's input hook.
pub struct InputContext<'a> {
    /// The cursor on the screen (the video mode's pixels), where the event leaves it.
    pub cursor: (i32, i32),
    /// The chat line being typed, which the plugin may edit its own way; `None` while the chat
    /// is closed or the game UI (the console, the menus) is up.
    pub chat: Option<ChatEdit<'a>>,
    /// The key the event presses, as `bind` names it (`w`, `MOUSE1`, `MWHEELUP`).
    pub key: Option<&'a str>,
}

/// The open chat line.
pub struct ChatEdit<'a> {
    /// What is typed: the plugin's edit is the line the engine keeps and sends.
    pub typed: &'a mut String,
    /// The most bytes the line holds.
    pub max_len: usize,
}
