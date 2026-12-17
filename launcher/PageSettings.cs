// The Settings tab (1.4): its pages as chips across the top (Game, Display, Upscaling, Frame generation, Picture,
// Controls, Folders, Advanced). Every row's default is the console's (Defaults.cs); a dot marks a row not at it, each
// page has Reset page, and a row that does nothing with the others as they are is greyed out with the reason first in
// its help. Controls has Change keys... for bindings.ini (the file F10's Controls page writes). Advanced has Further
// switches, each line checked as it is typed (Switches.cs).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    // A folder or file the launcher uses: its name, where it is (read only) and Change...
    class PathLine : Panel, IFlow
    {
        public readonly Label Head;
        public readonly FieldBox Field = new FieldBox(false);
        public readonly Button Change;

        public PathLine(string name, Button change)
        {
            BackColor = Color.Transparent;
            Head = Theme.Label(name, Theme.Body, Theme.Text);
            Field.Box.ReadOnly = true;
            Field.Box.AccessibleName = name;
            Change = change;
            Controls.AddRange(new Control[] { Head, Field, change });
        }

        public int Flow(int width)
        {
            int h = OptionsPanel.H, labelW = OptionsPanel.LabelW(width), bw = Math.Max(Theme.S(96), ButtonRow.Natural(Change)), dot = Theme.S(OptionsPanel.DotWidth);
            Head.MaximumSize = new Size(labelW - dot, 0);
            Head.Location = new Point(0, (h - Head.PreferredSize.Height) / 2);
            Field.SetBounds(labelW, 0, Math.Max(Theme.S(40), width - labelW - bw - Theme.S(8)), h);
            Change.SetBounds(width - bw, 0, bw, h);
            Size = new Size(width, Math.Max(h, Head.PreferredSize.Height));
            return Height;
        }
    }

    // Further switches' box: a text box that colours a line with a problem (RichTextBox, one line a switch, no wrapping).
    class SwitchBox : Panel, IFlow
    {
        public readonly RichTextBox Box = new LinesBox();

        // Enter is a new line here (the next switch; the box is saved as typed). Without this, the window's default
        // button (Play, the form's AcceptButton) took Enter before the box saw it, so Enter did nothing in the box.
        public class LinesBox : RichTextBox
        {
            public static bool Takes(Keys keys) { return (keys & Keys.KeyCode) == Keys.Enter && (keys & Keys.Modifiers) == Keys.None; }
            protected override bool IsInputKey(Keys keyData) { return Takes(keyData) || base.IsInputKey(keyData); }
        }
        [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr window, int message, IntPtr wparam, IntPtr lparam);

        public SwitchBox()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.Panel;
            Box.BorderStyle = BorderStyle.None;
            Box.BackColor = Theme.Panel; Box.ForeColor = Theme.Text; Box.Font = Theme.Mono;
            Box.WordWrap = false; Box.Multiline = true; Box.AcceptsTab = false; Box.DetectUrls = false;
            Box.ScrollBars = RichTextBoxScrollBars.Both;
            Box.HandleCreated += delegate { Theme.DarkScroll(Box); };
            Box.Enter += delegate { Invalidate(); };
            Box.Leave += delegate { Invalidate(); };
            Controls.Add(Box);
        }

        public int Flow(int width)
        {
            int h = Math.Max(Theme.S(56), 3 * Theme.Mono.Height + Theme.S(12));
            Size = new Size(width, h);
            Box.SetBounds(Theme.S(12), Theme.S(6), width - Theme.S(16), h - Theme.S(12));
            return h;
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), Theme.Panel, Box.Focused ? Theme.Accent : Theme.Edge);
        }

        // The lines of `lines` (from 1) in the warning colour, the others in the text's; the caret kept.
        public void Mark(ICollection<int> lines)
        {
            int start = Box.SelectionStart, length = Box.SelectionLength;
            SendMessage(Box.Handle, 0x000B, IntPtr.Zero, IntPtr.Zero);   // WM_SETREDRAW off
            Box.SelectAll();
            Box.SelectionColor = Theme.Text;
            int count = Box.Lines.Length;
            foreach (int line in lines)
            {
                if (line < 1 || line > count) continue;
                int from = Box.GetFirstCharIndexFromLine(line - 1), to = line < count ? Box.GetFirstCharIndexFromLine(line) : Box.TextLength;
                if (from < 0 || to <= from) continue;
                Box.Select(from, to - from);
                Box.SelectionColor = Theme.Warn;
            }
            Box.Select(start, length);
            SendMessage(Box.Handle, 0x000B, (IntPtr)1, IntPtr.Zero);
            Box.Invalidate();
        }
    }

    // A row of buttons with a name in the labels' column (Key bindings).
    class KeysLine : Panel, IFlow
    {
        readonly Label head;
        readonly ButtonRow row;

        public KeysLine(string name, ButtonRow buttons)
        {
            BackColor = Color.Transparent;
            head = Theme.Label(name, Theme.Body, Theme.Text);
            row = buttons;
            row.Same = false;
            row.Min = 96;
            Controls.Add(head);
            Controls.Add(row);
        }

        public int Flow(int width)
        {
            int labelW = OptionsPanel.LabelW(width);
            int h = Flows.Place(row, labelW, 0, width - labelW);
            head.Location = new Point(0, (Math.Min(h, Flows.ButtonH) - head.PreferredHeight) / 2);
            Size = new Size(width, h);
            return h;
        }
    }

    partial class MainForm
    {
        // The Settings tab's pages, by name: each a head (its title, what it is set to, Reset tab), a line about it and a
        // card of its rows.
        readonly Dictionary<string, Stack> settingsPages = new Dictionary<string, Stack>();
        readonly Dictionary<string, PageHead> settingsHeads = new Dictionary<string, PageHead>();
        readonly Dictionary<string, List<OptionsPanel>> pagePanels = new Dictionary<string, List<OptionsPanel>>();
        Stack settingsBody;
        UnderTabs settingsStrip;
        CardStack controlsPage;
        Label controlsAbout;
        Stack keyboardPart;
        bool padShown;   // the mode the Controls page shows: Controller
        bool padsAsked;  // `larp pads` runs
        CheckBox devBox;
        SwitchBox extraBox;
        PathLine gamePath, cachePath, dataPath, streamlinePath, bindingsPath;
        Label cacheSize;

        static readonly string[] SettingsNames = { "Graphics", "Upscaling & Frame generation", "Controls", "Game & Folders", "Advanced" };

        // A page's name as before 1.4 (and as other parts of the launcher say it) to the page that holds it now.
        static string SettingsName(string name)
        {
            switch (name)
            {
                case "Display": case "Picture": return "Graphics";
                case "Upscaling": case "Frame generation": return "Upscaling & Frame generation";
                case "Game": case "Folders": return "Game & Folders";
                default: return Array.IndexOf(SettingsNames, name) >= 0 ? name : "Graphics";
            }
        }

        partial void PageSettings()
        {
            settingsPages.Clear(); settingsHeads.Clear(); pagePanels.Clear();
            settingsStrip = new UnderTabs(SettingsNames);
            settingsStrip.AccessibleName = "Settings pages";
            settingsStrip.Large = true;
            settingsStrip.Picked += delegate(string name) { ShowSettings(name); };

            CardStack graphics = Page("Graphics", "The window, monitor, HDR and HUD, then ray tracing, the screen effects, colour and textures.");
            graphics.Add(Rows("Graphics", Group.Display), Section("Picture and ray tracing"), Rows("Graphics", Group.Picture),
                Buttons(Do("Console defaults…", delegate { PickDefaults(false); },
                    "Sets the console, texture detail and ray tracing as one console has them: Series S, Series X, dilih (the settings dilih-stable is tested and tuned with on our PCs), PlayStation 5 or PS5 Pro (from a datamine of the console versions' settings). The one that matches this card is picked first. Everything else stays as it is.")));

            CardStack upscaling = Page("Upscaling & Frame generation", "The upscaler, Ray Reconstruction, render size and sharpening, then the frame rate.");
            upscaling.Add(Rows("Upscaling & Frame generation", Group.Upscaling), Section("Frame generation"), Rows("Upscaling & Frame generation", Group.FrameGen),
                Buttons(Do("MFG Unlocker…", delegate { ShowTab("Add-ons"); }, "The MFG Unlocker is installed, checked and removed on the Add-ons tab.")));

            ControlsPage();

            CardStack game = Page("Game & Folders", "Runs your own copy of the game. No game files are included.");
            gamePath = new PathLine("Game", Do("Change…", PickGame, "Your own copy of the game: its game_scarlett_master.exe (or game.exe), in the folder that also holds shaders.rpf."));
            cachePath = new PathLine("Cache folder", Do("Change…", delegate { PickFolder("cache_dir", "A folder for larp's caches (translated shaders and pipelines: several GB). Cancel to go back to the default."); }, "Where larp keeps the translated shaders and pipelines (several GB). By default this install's cache folder (beside dilih-stable.exe), as before 1.4. Cancel in the folder picker goes back to the default."));
            dataPath = new PathLine("Data folder", Do("Change…", delegate { PickFolder("data_dir", "The folder of the game's saves and settings (the F10 menu's too). Cancel to go back to the default."); }, "The folder of the game's saves and settings.ini (F10's too). By default this install's data folder (beside dilih-stable.exe), as before 1.4: after an update, Bring over from an older version copies them in."));
            streamlinePath = new PathLine("Streamline folder", Do("Change…", PickStreamline, "NVIDIA's Streamline SDK, for DLSS frame generation through Streamline. The package has one beside larp.exe."));
            bindingsPath = new PathLine("Mouse and keys", Do("Change…", PickBindings, "The bindings.ini a run is given: the one beside larp.exe (F10's Controls page writes it), or one of your own."));
            cacheSize = Theme.Label("", Theme.Small, Theme.Dim);
            game.Add(gamePath, Rows("Game & Folders", Group.Game), Section("Folders and updates"), cachePath, dataPath, streamlinePath, bindingsPath, Buttons(
                Do("Bring over from an older version…", delegate { CarryOver.Pick(this, store, Carried); },
                    "After an update: your saves, settings, keys and cache from an older folder. Also its compiled pipelines (the first start is fast) and, when this install has no saves yet, its saves and settings. Nothing in the old folder is deleted, and your saves here are never overwritten."),
                Do("Clean old cache", CleanCache,
                    "Deletes what this version cannot use from the cache folder: shaders of older versions and of other switch combinations, pipelines of other graphics drivers, pipelines not used for two months and leftovers of a crash. Your saves, settings and the game's files are never touched.")), cacheSize);

            CardStack advanced = Page("Advanced", "Settings few players change, further switches, add-ons you own and the steps Play takes by itself.");
            advanced.Add(Rows("Advanced", Group.Advanced));
            AdvancedParts(advanced);

            List<Control> parts = new List<Control>();
            foreach (string n in SettingsNames) parts.Add(settingsPages[n]);
            settingsBody = AddTab("Settings", null, true,
                delegate { int n = 0; foreach (Opt o in opts) if (o.Group != Group.Addons && Defaults.Moved(o, store)) n++; return n == 0 ? "" : n + " changed"; },
                delegate { if (settingsStrip.Current == "Controls") FindPads(); },
                parts.ToArray());
            tabs[tabs.Count - 1].Top = settingsStrip;
            Controls.Add(settingsStrip);
            settingsStrip.Visible = false;
            SettingsPage(SettingsName(store.Get("settings_page", "Graphics")));

            refreshers.Add(delegate
            {
                string exe = store.Get("game_exe", "");
                gamePath.Field.Box.Text = exe.Length > 0 ? exe : "(not set)";
                ShowPaths();
                if (extraBox != null && !extraBox.Box.Focused && extraBox.Box.Text.Replace("\r", "") != store.Get("extra", "")) { extraBox.Box.Text = store.Get("extra", ""); CheckSwitches(); }
                foreach (KeyValuePair<string, PageHead> h in settingsHeads) h.Value.Hint.Text = SettingsHint(h.Key);
            });
            ShowCacheSize();
        }

        // What a Settings page is set to, a word or two beside its title.
        string SettingsHint(string page)
        {
            switch (page)
            {
                case "Graphics":
                {
                    string chosen = Settings.Value(store, opts, "resolution"), size = Settings.Resolved(chosen);
                    return Settings.Shape(size) ?? size.Split('x')[1] + "p";
                }
                case "Upscaling & Frame generation":
                {
                    string u = Settings.Value(store, opts, "upscaler"), f = Settings.Value(store, opts, "framegen");
                    return (u == "dlss" ? (Settings.Value(store, opts, "rr") == "on" ? "DLSS RR" : "DLSS") : u == "fsr" ? "FSR" : u == "dittosr" ? "DittoSR" : "TAA") + (f == "off" ? "" : " + " + f);
                }
                case "Controls":
                    return Settings.PadOnly(store) ? (padSummary.Length > 0 ? padSummary : "Controller") : "KB & Mouse";
                case "Game & Folders":
                    return Settings.Value(store, opts, "console") == "series-s" ? "Series S" : "Series X";
                default:
                    return Settings.Dev(store) ? "Developer mode" : "";
            }
        }

        // A page of the Settings tab: its head with Reset tab, a line about it, and the card its rows go on.
        CardStack Page(string name, string about)
        {
            Stack page = new Stack(Theme.Base);
            page.Gap = 10;
            string at = name;
            PageHead head = new PageHead(name, Do("Reset tab", delegate { ResetPage(at); },
                "Puts every setting on this page back to its default (the console's own), after asking. Settings on other pages stay.", ButtonKind.Ghost));
            Label line = Theme.Label(about, Theme.Small, Theme.Dim);
            CardStack card = new CardStack();
            card.Gap = 10;
            page.Add(head, line, card);
            settingsPages[name] = page;
            settingsHeads[name] = head;
            if (name == "Controls") controlsAbout = line;
            return card;
        }

        // A heading inside a page's card.
        static Label Section(string text) { return Theme.Label(text, Theme.Strong, Theme.Text); }

        // The rows of `group` on Settings page `page`.
        OptionsPanel Rows(string page, Group group)
        {
            OptionsPanel rows = new OptionsPanel(store, help, Px(400), Settings.In(opts, group), Changed);
            // The control mode's rows shown or hidden: the page laid out again.
            rows.HeightChanged += delegate { Relayout(); };
            panels.Add(rows);
            List<OptionsPanel> list;
            if (!pagePanels.TryGetValue(page, out list)) pagePanels[page] = list = new List<OptionsPanel>();
            list.Add(rows);
            return rows;
        }

        void ResetPage(string page)
        {
            List<OptionsPanel> list;
            if (!pagePanels.TryGetValue(page, out list)) return;
            List<Opt> rows = new List<Opt>();
            foreach (OptionsPanel p in list) rows.AddRange(p.Rows);
            List<Opt> moved = rows.FindAll(o => o.Disabled == null && Settings.ShownIn(o, store) && Defaults.Moved(o, store));
            if (moved.Count == 0) { Say(page + ": every setting is at its default already."); return; }
            List<string> what = new List<string>();
            foreach (Opt o in moved)
            {
                string[] names = o.NamesFor != null ? o.NamesFor(store) : o.Names;
                int d = Array.IndexOf(o.Values, Defaults.Of(o, store));
                what.Add(o.Label + " → " + (d < 0 ? Defaults.Of(o, store) : names[d].Split(new string[] { " · " }, StringSplitOptions.None)[0]));
            }
            if (!Ask.Show(this, new Question
                {
                    Title = "Reset " + page, Does = "Puts the settings with a dot on this page back to the console's default.",
                    Why = "Settings on other pages stay as they are.", Changes = string.Join("\n", what.ToArray()),
                    Undo = "pick your values again", Go = "Reset " + moved.Count + " setting" + (moved.Count == 1 ? "" : "s"), Stay = "Cancel"
                })) return;
            List<string> changed = Defaults.ResetPage(store, rows);
            SaveStore();
            Changed();
            Say(changed.Count == 0 ? page + ": nothing to put back." : "Back to the default: " + string.Join(", ", changed.ToArray()) + ".");
        }

        // Ctrl+Tab / Ctrl+Shift+Tab (Shortcuts): the next or previous page, round.
        partial void NextSettingsPage(int step)
        {
            if (settingsStrip == null) return;
            ShowSettings(Shortcuts.Next(SettingsNames, settingsStrip.Current, step));
        }

        partial void SettingsPage(string name)
        {
            name = SettingsName(name);
            if (settingsBody == null) return;
            foreach (KeyValuePair<string, Stack> p in settingsPages) settingsBody.Show(p.Value, p.Key == name);
            settingsStrip.Current = name;
            store.Set("settings_page", name);
            help.Set("Settings", HelpPane.Hint);
            if (name == "Controls" && IsHandleCreated) FindPads();
        }

        // ---- Controls ----

        void ControlsPage()
        {
            CardStack card = Page("Controls", "Keyboard & Mouse or Controller, and the options of each.");
            controlsPage = card;
            card.Add(Rows("Controls", Group.Controls));
            keyboardPart = new Stack(Theme.Surface);
            keyboardPart.Gap = 10;
            Button change = Do("Change keys…", EditKeys, "Rebinds the keys and mouse buttons, a situation at a time (on foot, in a vehicle, flying, menus), as F10's Controls page does, in the same file: bindings.ini beside larp.exe. Taken at the game's next start.");
            keyboardPart.Add(Section("Keyboard and mouse"), Rows("Controls", Group.Keyboard), new KeysLine("Key bindings", Buttons(change,
                Do("Open bindings.ini", OpenBindings, "Opens the bindings.ini larp reads in your text editor (made from the default layout first if there is none). control = key, key ... a line; # starts a comment. Read at the game's start."),
                Do("Reset controls", delegate { ResetKeys(false); }, "Puts bindings.ini back to the layout for the game's Default control scheme, after asking (your file is kept as bindings.ini.bak)."),
                Do("Classic keys", delegate { ResetKeys(true); }, "Puts bindings.ini to the layout for the game's Classic control scheme (Settings > Controls > Control scheme: Classic in the game), after asking (your file is kept as bindings.ini.bak)."))));
            card.Add(keyboardPart);
            padShown = Settings.PadOnly(store);
            card.Show(keyboardPart, !padShown);
        }

        // After a row's new value: the control mode changed, every page's rows for it again (Settings.ShownIn).
        partial void ModeShown()
        {
            bool pad = Settings.PadOnly(store);
            if (pad == padShown || controlsPage == null) return;
            padShown = pad;
            foreach (OptionsPanel p in panels) p.Grey();
            controlsPage.Show(keyboardPart, !pad);
            Relayout();
        }

        // The bindings.ini the Controls page edits: the one a run is given (a picked one, else beside larp.exe, made from
        // the default layout when there is none). 1.4: F10's Controls page writes the same file.
        string BindingsIni()
        {
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher (nor in a bin folder beside it).", true); return null; }
            string set = store.Get("bindings", "");
            if (Settings.PickedBindings(set)) return set;
            string path = Settings.ShippedBindings(larp);
            try { KeyBindings.Ensure(path); }
            catch (Exception e) { Say("bindings.ini could not be made: " + e.Message, true); return null; }
            return path;
        }

        void EditKeys()
        {
            string path = BindingsIni();
            if (path == null) return;
            string said = KeyBindings.Edit(this, path);
            Say(said ?? "bindings.ini: " + path + ". larp reads it at the game's start.", said != null);
        }

        void OpenBindings()
        {
            string path = BindingsIni();
            if (path == null) return;
            try
            {
                Process.Start(path);
                Say("bindings.ini: " + path + ". larp reads it at the game's start.");
            }
            catch (Exception e) { Say("bindings.ini could not be opened: " + e.Message, true); }
        }

        void ResetKeys(bool classic)
        {
            string path = BindingsIni();
            if (path == null) return;
            string scheme = classic ? "Classic" : "Default";
            if (!Ask.Show(this, new Question
                {
                    Title = scheme + " keys", Does = "Puts bindings.ini to the layout for the game's " + scheme + " control scheme.",
                    Changes = path, Undo = "Your file is kept as bindings.ini.bak beside it: copy it back.", Go = "Use the " + scheme + " keys", Stay = "Cancel"
                })) return;
            try
            {
                bool kept = KeyBindings.Reset(path, classic);
                Say("bindings.ini has the " + scheme + " layout" + (kept ? " (your file is kept as bindings.ini.bak)" : "") + ". Use the " + scheme + " control scheme in the game's Settings > Controls.");
            }
            catch (Exception e) { Say("bindings.ini could not be written: " + e.Message, true); }
        }

        // Asks larp.exe which controllers are connected (hidden, off the window's thread), and shows it on the
        // Controls page. Again each time the page is shown: a pad plugged in since shows.
        partial void FindPads()
        {
            string larp = Settings.LarpExe();
            if (larp == null || padsAsked || game != null || controlsAbout == null) return;
            padsAsked = true;
            bool first = !store.Has("controls") && store.Get("pads_asked", "") != "1";
            if (padSummary.Length == 0) controlsAbout.Text = "Looking for controllers...";
            bool sdl = File.Exists(Path.Combine(Path.GetDirectoryName(larp), "SDL3.dll"));
            Thread t = new Thread(delegate()
            {
                string said = Pads.Ask(larp);
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        padsAsked = false;
                        List<Pads.Pad> pads = Pads.Parse(said);
                        // A new install's first start: the mode for what is connected, once.
                        if (said != null && first && !store.Has("controls") && game == null)
                        {
                            store.Set("controls", Settings.FirstMode(pads.Count));
                            store.Set("pads_asked", "1");
                            SaveStore();
                            ModeShown();
                            if (Settings.PadOnly(store)) Say("A controller is connected: Controls > Play with is Controller (Keyboard & Mouse is there too).");
                        }
                        if (controlsAbout.IsDisposed) return;
                        controlsAbout.Text = said == null ? "Keyboard & Mouse or Controller, and the options of each." : Pads.Status(pads, sdl);
                        controlsAbout.ForeColor = sdl || said == null ? Theme.Dim : Theme.Warn;
                        // A DualShock 4 alone: the DualSense's rows dimmed with why (rumble, prompts and the light bar
                        // stay); they still take a value, for a DualSense plugged in later.
                        string only = Pads.DualSenseOnly(pads);
                        foreach (Opt o in opts)
                            if (o.Key == "ds_triggers" || o.Key == "ds_trigger_strength" || o.Key == "ds_haptics") o.Dim = only;
                        foreach (OptionsPanel p in panels) p.Grey();
                        padSummary = said == null ? "" : Pads.Summary(pads);
                        Fill();
                    });
                }
                catch (InvalidOperationException) { padsAsked = false; }   // the window is gone
            });
            t.IsBackground = true;
            t.Start();
        }

        // ---- Folders ----

        void ShowPaths()
        {
            if (cachePath == null) return;
            string larp = Settings.LarpExe();
            string root = larp != null ? Settings.Root(larp) : Path.GetDirectoryName(Application.ExecutablePath);
            cachePath.Field.Box.Text = Settings.Folder(store, "cache_dir", "(default: " + Settings.CacheDefault(root) + ")");
            dataPath.Field.Box.Text = Settings.Folder(store, "data_dir", "(default: " + Settings.DataDefault() + ")");
            streamlinePath.Field.Box.Text = Settings.Folder(store, "streamline_dir", "(default: streamline beside larp.exe)");
            string bindings = store.Get("bindings", "");
            // A picked file that is gone (carried over from another build), or an older launcher's controls.ini or simple
            // layout choice, is cleared, not kept hidden (#231): the default (bindings.ini beside larp.exe) is used then.
            // The same for a picked file of an older version's layout (#414), which larp does not read.
            if (bindings.Length > 0 && !Settings.PickedBindings(bindings))
            {
                bool old = File.Exists(bindings) && Settings.OldKeyLayout(bindings);
                store.Set("bindings", ""); SaveStore();
                if (old) Say("Mouse and keys: " + bindings + " is an older version's key file, which this version does not read. The default bindings.ini is used; set your keys again on the Controls page.", true);
            }
            bindingsPath.Field.Box.Text = Settings.BindingsShown(store, opts, larp);
        }

        // The cache folder's size beside Clean old cache, counted off this thread (a cache has many files).
        void ShowCacheSize()
        {
            string larp = Settings.LarpExe();
            if (larp == null || cacheSize == null) return;
            string dir = Settings.Environment_(store, opts, larp)["LARP_CACHE_DIR"];
            Label shown = cacheSize;
            shown.Text = "Cache: counting…";
            ThreadPool.QueueUserWorkItem(delegate
            {
                string text = CacheClean.SizeText(dir);
                try { BeginInvoke((MethodInvoker)delegate { if (!shown.IsDisposed) { shown.Text = text; Relayout(); } }); }
                catch (InvalidOperationException) { }   // the window closed meanwhile
            });
        }

        // Clean old cache: `larp clean-cache` off this thread, its line in the status, then the new size.
        void CleanCache()
        {
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher (nor in a bin folder beside it).", true); return; }
            if (game != null || precompiling != null) { Say("Clean old cache: after the game (or Prepare shaders) has closed."); return; }
            Dictionary<string, string> env = Settings.Environment_(store, opts, larp);
            Busy(true);
            Say("Cleaning the cache…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                string said = CacheClean.Run(larp, env, false);
                try { BeginInvoke((MethodInvoker)delegate { Busy(false); Say(said); ShowCacheSize(); }); }
                catch (InvalidOperationException) { }   // the window closed meanwhile
            });
        }

        // Cancel: back to the default. The data folder holds settings.ini: its values come in. A Data folder that is the
        // game's own data or its saves is refused, the old one kept (#350: the game then looked one level too deep).
        void PickFolder(string key, string about)
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = about;
                d.ShowNewFolderButton = true;
                string picked = d.ShowDialog(this) == DialogResult.OK ? Path.GetFullPath(d.SelectedPath) : "";
                string refused = key == "data_dir" ? SavesGuard.DataFolderProblem(picked) : null;
                if (refused != null) { Say(refused, true); return; }
                store.Set(key, picked);
                SaveStore();
                if (key == "cache_dir") ShowCacheSize();
                if (key == "data_dir") Pull();
                Fill();
            }
        }

        // The folder of sl.interposer.dll: the folder given, or below it (an SDK's bin\x64).
        static string InterposerFolder(string folder, int depth)
        {
            try
            {
                if (File.Exists(Path.Combine(folder, "sl.interposer.dll"))) return folder;
                if (depth == 0) return null;
                foreach (string sub in Directory.GetDirectories(folder))
                {
                    string name = Path.GetFileName(sub).ToLowerInvariant();
                    if (name == "development" || name == "arm64" || name == "x86") continue;   // unsigned or other builds
                    string found = InterposerFolder(sub, depth - 1);
                    if (found != null) return found;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return null;
        }

        // Cancel: larp's own place (a streamline folder beside larp.exe).
        void PickStreamline()
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = "The folder of NVIDIA's Streamline SDK (its bin\\x64 holds sl.interposer.dll), for DLSS frame generation through Streamline. Cancel for larp's default: a streamline folder beside larp.exe.";
                d.ShowNewFolderButton = false;
                string found = "";
                if (d.ShowDialog(this) == DialogResult.OK)
                {
                    found = InterposerFolder(d.SelectedPath, 3);
                    if (found == null) { Ask.Tell(this, "Streamline folder", "No sl.interposer.dll in that folder or below it."); return; }
                }
                store.Set("streamline_dir", found);
                SaveStore();
                Fill();
            }
        }

        // Mouse and keys: the default (the bindings.ini beside larp.exe) or a bindings.ini of the player's own. Closing the
        // menu, or Cancel in the file dialog, changes nothing.
        ContextMenuStrip bindingsMenu;
        void PickBindings()
        {
            bindingsMenu = new ContextMenuStrip();
            bindingsMenu.Items.Add("Default: bindings.ini beside larp.exe", null, delegate { SetBindings(""); });
            bindingsMenu.Items.Add("A bindings.ini of my own...", null, delegate { PickBindingsFile(); });
            string set = store.Get("bindings", "");
            bool own = Settings.PickedBindings(set);
            ((ToolStripMenuItem)bindingsMenu.Items[0]).Checked = !own;
            ((ToolStripMenuItem)bindingsMenu.Items[1]).Checked = own;
            bindingsMenu.Show(bindingsPath.Field, new Point(0, bindingsPath.Field.Height));
        }

        void SetBindings(string value) { store.Set("bindings", value); SaveStore(); Fill(); }

        void PickBindingsFile()
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = "Your mouse and keyboard bindings (a bindings.ini). Cancel: no change.";
                d.Filter = "Bindings (*.ini)|*.ini|All files (*.*)|*.*";
                if (d.ShowDialog(this) != DialogResult.OK) return;
                if (Settings.OldKeyLayout(d.FileName)) { Say("That is an older version's key file, which this version does not read: not used. Set your keys on the Controls page.", true); return; }
                SetBindings(d.FileName);
            }
        }

        // ---- Advanced: Further switches, owned add-ons, Developer mode, Prepare shaders ----

        CardStack advancedCard;

        void AdvancedParts(CardStack card)
        {
            advancedCard = card;
            extraBox = new SwitchBox();
            extraBox.Box.AccessibleName = "Further switches";
            extraBox.Box.Text = store.Get("extra", "");
            Label problems = Theme.Label("", Theme.Small, Theme.Warn);
            extraProblems = problems;
            const string extraHelp = "One NAME=value a line, for example REFLEX=boost (LARP_ is put in front). They override the lists. A setting given here is fixed for the run: the F10 menu cannot change it. A line in yellow has a problem: no '=', or a name larp doesn't know (it is still given to the game).";
            System.Windows.Forms.Timer later = new System.Windows.Forms.Timer();
            later.Interval = 300;
            later.Tick += delegate { later.Stop(); CheckSwitches(); };
            extraBox.Box.TextChanged += delegate
            {
                if (extraBox.Box.Text.Replace("\r", "") == store.Get("extra", "")) return;
                store.Set("extra", extraBox.Box.Text.Replace("\r", ""));
                // DEV=1 typed or taken out: the Developer mode box and the mark above Play follow.
                DevShown();
                later.Stop(); later.Start();
            };
            extraBox.Box.Leave += delegate { SaveStore(); };
            extraBox.Box.Enter += delegate { help.Set("Further switches", extraHelp); };
            extraBox.Box.MouseEnter += delegate { help.Set("Further switches", extraHelp); };

            // Owned add-ons: the store ids larp tells the game the player owns (Settings.OwnedIds; LARP_OWNED).
            const string ownedHelp = "Store IDs of add-ons you own on your Xbox account, separated by commas (e.g. 9PN4LLBR8RCH = Ultimate Edition Upgrade). larp.log lists every add-on the game asks about (search 'store:').";
            FieldBox owned = new FieldBox(false);
            Speak.Name(owned.Box, "Owned add-ons", ownedHelp);
            owned.Box.Font = Theme.Mono;
            owned.Box.Text = store.Get("owned_addons", "");
            owned.Box.TextChanged += delegate { string dropped; store.Set("owned_addons", Settings.OwnedIds(owned.Box.Text, out dropped)); };
            owned.Box.Enter += delegate { help.Set("Owned add-ons", ownedHelp); };
            owned.Box.MouseEnter += delegate { help.Set("Owned add-ons", ownedHelp); };
            owned.Box.Leave += delegate
            {
                string dropped;
                owned.Box.Text = Settings.OwnedIds(owned.Box.Text, out dropped);
                SaveStore();
                help.Set("Owned add-ons", dropped.Length == 0 ? ownedHelp : "Not store IDs (12 letters and digits), dropped: " + dropped + ". " + ownedHelp);
            };

            // Developer mode: DEV=1 in Further switches (Settings.WithDev), shown as a box; turning it on asks first.
            devBox = new CheckBox();
            devBox.Text = "On: LARP_DEV=1, test switches known to break the game take effect (testing only)";
            devBox.Font = Theme.Body; devBox.ForeColor = Theme.Text; devBox.BackColor = Theme.Surface; devBox.UseMnemonic = false;
            devBox.FlatStyle = FlatStyle.Flat; devBox.FlatAppearance.BorderColor = Theme.Edge;
            devBox.AutoCheck = false;
            devBox.Checked = Settings.Dev(store);
            devBox.Click += delegate { DevMode(!Settings.Dev(store)); };
            const string devHelp = "Gives the game LARP_DEV=1 (the same as DEV=1 in Further switches): test switches typed into Further switches that are known to break the picture or crash the game take effect (larp ignores them otherwise). No setting needs it: every row and value is offered without it. For testing only; bug reports from Developer mode may not be looked at. Turning it on asks first.";
            devBox.Enter += delegate { help.Set("Developer mode", devHelp); };
            devBox.MouseEnter += delegate { help.Set("Developer mode", devHelp); };

            card.Add(new LabeledLine("Further switches", extraBox), problems, new LabeledLine("Owned add-ons", owned), new LabeledLine("Developer mode", devBox));
            card.Show(problems, false);
            extraBox.Box.HandleCreated += delegate { CheckSwitches(); };
        }

        Label extraProblems;

        // Further switches' lines with a problem in yellow, and why under the box.
        void CheckSwitches()
        {
            if (extraBox == null || extraBox.IsDisposed) return;
            List<Switches.Problem> found = Switches.Check(extraBox.Box.Text, Switches.Known);
            List<int> lines = new List<int>();
            List<string> said = new List<string>();
            foreach (Switches.Problem p in found) { if (!lines.Contains(p.Line)) lines.Add(p.Line); if (said.Count < 4) said.Add("Line " + p.Line + ": " + p.Text); }
            if (found.Count > 4) said.Add("and " + (found.Count - 4) + " more.");
            if (extraBox.Box.IsHandleCreated) extraBox.Mark(lines);
            string text = string.Join("\n", said.ToArray());
            if (extraProblems.Text != text || advancedCard.Showing(extraProblems) != (text.Length > 0))
            {
                extraProblems.Text = text;
                advancedCard.Show(extraProblems, text.Length > 0);
                Relayout();
            }
        }

        partial void DevBoxShown(bool on)
        {
            if (devBox != null && !devBox.IsDisposed && devBox.Checked != on) devBox.Checked = on;
        }
    }
}
