// Keyboard shortcuts of the main window (1.4, owner 12-12: a small set): Ctrl+1 to Ctrl+6 show the tabs in the sidebar's
// order, Ctrl+Enter is Play, Ctrl+Tab and Ctrl+Shift+Tab the next and previous Settings page (on Settings; as 1.3.4). Esc closes the launcher's dialogs (each has its Cancel or Close; the key editor's only when no
// key is being recorded). Not while a text field has the focus for Ctrl+Enter (a field of several lines takes it as a
// new line); Ctrl+digits type nothing in a field, so they work there too. The key editor is a window of its own: its keys
// never reach these.
using System;
using System.Windows.Forms;

namespace Larp
{
    static class Shortcuts
    {
        // What `keys` does with `tabs` tabs: "tab <n>" (0 first), "play", or null (nothing: the key goes on as before).
        // `inText`: a text field has the focus.
        public static string For(Keys keys, int tabs, bool inText)
        {
            Keys code = keys & Keys.KeyCode, mods = keys & Keys.Modifiers;
            if (code == Keys.Tab && mods == (Keys.Control | Keys.Shift)) return "page -1";
            if (mods != Keys.Control) return null;
            if (code == Keys.Tab) return "page 1";
            int n = code >= Keys.D1 && code <= Keys.D9 ? code - Keys.D1 : code >= Keys.NumPad1 && code <= Keys.NumPad9 ? code - Keys.NumPad1 : -1;
            if (n >= 0) return n < tabs ? "tab " + n : null;
            if (code == Keys.Enter && !inText) return "play";
            return null;
        }

        // The page `step` on from `now` in `pages`, round (the first after the last).
        public static string Next(string[] pages, string now, int step)
        {
            int at = Array.IndexOf(pages, now);
            if (at < 0) return pages[0];
            return pages[((at + step) % pages.Length + pages.Length) % pages.Length];
        }

        // The shortcut shown for tab `n` (0 first), and Play's.
        public static string TabKey(int n) { return n < 9 ? "Ctrl+" + (n + 1) : null; }
        public const string PlayKey = "Ctrl+Enter";
    }

    partial class MainForm
    {
        ToolTip keyTips;

        protected override bool ProcessCmdKey(ref Message msg, Keys keyData)
        {
            Control focused = ActiveControl;
            while (focused is ContainerControl && ((ContainerControl)focused).ActiveControl != null) focused = ((ContainerControl)focused).ActiveControl;
            string what = Shortcuts.For(keyData, tabs.FindAll(t => t.Under == null).Count /* the sidebar's: the VISE page is last */, focused is TextBoxBase);
            if (what == "play")
            {
                if (playButton != null && playButton.Enabled) Play();
                return true;
            }
            if (what != null && what.StartsWith("tab "))
            {
                ShowTab(int.Parse(what.Substring(4)));
                return true;
            }
            // Ctrl+Tab on the Settings tab: its pages; elsewhere the key goes on as before.
            if (what != null && what.StartsWith("page ") && current >= 0 && current < tabs.Count && tabs[current].Name == "Settings")
            {
                NextSettingsPage(int.Parse(what.Substring(5)));
                return true;
            }
            return base.ProcessCmdKey(ref msg, keyData);
        }

        partial void NextSettingsPage(int step);

        // The shortcuts in the tooltips of the sidebar's tabs and of Play (again after each Build).
        void ShortcutTips()
        {
            if (keyTips != null) keyTips.Dispose();
            keyTips = new ToolTip();
            for (int n = 0; n < tabs.Count; n++)
                if (Shortcuts.TabKey(n) != null && tabs[n].Under == null) keyTips.SetToolTip(tabs[n].Nav, tabs[n].Name + " (" + Shortcuts.TabKey(n) + ")");
            keyTips.SetToolTip(playButton, "Play (" + Shortcuts.PlayKey + ")");
        }
    }
}
