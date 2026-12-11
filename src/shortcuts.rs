//! Keyboard shortcuts: Search's set with Ctrl for Cmd, plus the usual
//! Windows keys where they don't clash with Search's.

use crate::engine::KeyPress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    NewTab,
    CloseTab,
    CloseWindow,
    ReopenClosed,
    OpenAddress,
    Back,
    Forward,
    PrevTab,
    NextTab,
    /// Most-recently-used switcher; `back` walks the other way.
    RecentTab { back: bool },
    Reload,
    ReloadHard,
    Stop,
    ToggleLayout,
    Fold,
    Duplicate,
    CopyAddress,
    PasteAndGo,
    /// 0-based; 8 means the last tab.
    SelectTab(usize),
    Settings,
    /// Reading mode on or off (Search's Shift+Cmd+R).
    Reader,
    /// Switch to an open tab (Search's Cmd+K).
    SearchTabs,
    /// Point at things on the page to hide them (Search's Shift+Cmd+H).
    Hide,
    /// What is hidden on this site (Search's Shift+Cmd+U).
    Hidden,
    /// Ctrl+Z while pointing: the last thing hidden comes back. Never from
    /// the key table: only while pointing does Ctrl+Z mean this.
    UndoHide,
    /// A private tab (Search's Shift+Cmd+N).
    NewPrivateTab,
    /// Alt+1 to Alt+9: the Nth space (Search's Ctrl+1–9 on the Mac).
    Space(usize),
    /// Ctrl+Alt+N: Split View (Search's Option+Cmd+N).
    SplitView,
    /// Ctrl+Shift+B: keep the page in front (Search's Shift+Cmd+B).
    Bookmark,
    /// Ctrl+Shift+O: the bookmarks (a Windows extra, as in Chrome and Edge).
    Bookmarks,
}

const VK_TAB: u32 = 0x09;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_F5: u32 = 0x74;
const VK_F6: u32 = 0x75;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_PERIOD: u32 = 0xBE;
const VK_OEM_4: u32 = 0xDB; // [
const VK_OEM_6: u32 = 0xDD; // ]

pub fn command(k: KeyPress) -> Option<Command> {
    use Command::*;
    let key = |c: char| c as u32;
    let (c, s, a) = (k.ctrl, k.shift, k.alt);
    Some(match k.vk {
        // Search's keys (Cmd → Ctrl).
        v if c && !a && !s && v == key('T') => NewTab,
        v if c && !a && !s && v == key('W') => CloseTab,
        v if c && !a && s && v == key('W') => CloseWindow,
        v if c && !a && s && v == key('T') => ReopenClosed,
        v if c && !a && !s && v == key('L') => OpenAddress,
        VK_OEM_4 if c && !a && !s => Back,
        VK_OEM_6 if c && !a && !s => Forward,
        VK_OEM_4 if c && !a && s => PrevTab,
        VK_OEM_6 if c && !a && s => NextTab,
        VK_TAB if c && !a => RecentTab { back: s },
        v if c && !a && !s && v == key('R') => Reload,
        v if c && a && !s && v == key('R') => ReloadHard,
        VK_OEM_PERIOD if c && !a && !s => Stop,
        v if c && !a && s && v == key('S') => ToggleLayout,
        v if c && !a && !s && v == key('S') => Fold,
        v if c && !a && !s && v == key('D') => Duplicate,
        v if c && !a && s && v == key('C') => CopyAddress,
        v if c && !a && s && v == key('V') => PasteAndGo,
        v if c && !a && !s && (key('1')..=key('8')).contains(&v) => SelectTab((v - key('1')) as usize),
        v if c && !a && !s && v == key('9') => SelectTab(8),
        VK_OEM_COMMA if c && !a && !s => Settings,
        v if c && !a && s && v == key('R') => Reader,
        v if c && !a && !s && v == key('K') => SearchTabs,
        v if c && !a && s && v == key('H') => Hide,
        v if c && !a && s && v == key('U') => Hidden,
        v if c && !a && s && v == key('N') => NewPrivateTab,
        v if c && !a && s && v == key('B') => Bookmark,
        v if c && !a && s && v == key('O') => Bookmarks,
        v if a && !c && !s && (key('1')..=key('9')).contains(&v) => Space((v - key('1')) as usize),
        v if c && a && !s && v == key('N') => SplitView,
        // Windows extras that don't clash with the above.
        VK_LEFT if a && !c && !s => Back,
        VK_RIGHT if a && !c && !s => Forward,
        VK_F5 if !c && !a && !s => Reload,
        VK_F5 if (c || s) && !a => ReloadHard,
        VK_PRIOR if c && !a && !s => PrevTab,
        VK_NEXT if c && !a && !s => NextTab,
        v if a && !c && !s && v == key('D') => OpenAddress,
        VK_F6 if !c && !a && !s => OpenAddress,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(vk: u32, ctrl: bool, shift: bool, alt: bool) -> KeyPress {
        KeyPress { vk, ctrl, shift, alt }
    }

    #[test]
    fn maps_keys() {
        assert_eq!(command(k('T' as u32, true, false, false)), Some(Command::NewTab));
        assert_eq!(command(k('T' as u32, true, true, false)), Some(Command::ReopenClosed));
        assert_eq!(command(k('9' as u32, true, false, false)), Some(Command::SelectTab(8)));
        assert_eq!(command(k('3' as u32, true, false, false)), Some(Command::SelectTab(2)));
        assert_eq!(command(k(VK_TAB, true, true, false)), Some(Command::RecentTab { back: true }));
        assert_eq!(command(k(VK_LEFT, false, false, true)), Some(Command::Back));
        assert_eq!(command(k('S' as u32, true, true, false)), Some(Command::ToggleLayout));
        assert_eq!(command(k('R' as u32, true, true, false)), Some(Command::Reader));
        assert_eq!(command(k('K' as u32, true, false, false)), Some(Command::SearchTabs));
        assert_eq!(command(k('H' as u32, true, true, false)), Some(Command::Hide));
        assert_eq!(command(k('Z' as u32, true, false, false)), None);
        assert_eq!(command(k('A' as u32, true, false, false)), None);
        assert_eq!(command(k('0' as u32, true, false, false)), None);
    }
}
