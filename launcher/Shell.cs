// The launcher's window (1.4): tabs down the left (Play, System, Settings, Add-ons, Saves, Console; GitHub at the
// bottom; the VISE page is reached from Add-ons), the tab shown beside them, centred on a wide window with its help as a column beside it, and the status
// line at the bottom. The window can be resized, follows the scaling of the display it is on, Windows' text size and
// High Contrast, and opens at a size that fits the screen. Each tab is a file of its own (Page*.cs, partial methods
// here: a tab's file left out leaves its tab out). What a run does (the shader heap, preparing shaders, starting and
// watching larp) is here, as before 1.4 in Launcher.cs.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    partial class MainForm : Form
    {
        readonly Store store = Store.Load();
        // Every row; the Resolution rows with LARP_EXTRA_RESOLUTIONS' sizes when it is on (read once, at the start).
        readonly Opt[] opts;
        readonly List<OptionsPanel> panels = new List<OptionsPanel>();
        readonly System.Windows.Forms.Timer watch = new System.Windows.Forms.Timer();
        // What the tabs show again after a change (a setting, a run, a check): each tab adds its own.
        readonly List<Action> refreshers = new List<Action>();

        HelpPane help;
        Label status;
        Area sidebar;
        Panel content;
        LogoBox logo;
        Label brand, versionLabel, devMark;

        // A tab: its name, its page, its entry in the sidebar, the value beside the entry, what it does when shown, and
        // whether the help card is beside it.
        // Under: the sidebar tab a page belongs to (the VISE page: "Add-ons"), whose entry stays lit; null: in the sidebar.
        class Tab { public string Name; public Stack Body; public Control Top; public NavButton Nav; public Func<string> Meta; public Action Shown; public bool Help; public string Under; }
        readonly List<Tab> tabs = new List<Tab>();
        int current;
        bool building, laying, busy;

        Process game;
        StreamWriter log;
        string logPath = "";
        IntPtr window = IntPtr.Zero;
        DateTime windowSeen;
        int placed;        // 0: not yet, 1: moved to the chosen display (or not wanted)
        bool quitting;     // closed while the game runs: end with it
        string padSummary = "";   // the controllers `larp pads` found, short ("" until it answered)
        string cardSaid = "";   // what Coherent.Says said last (said again only when it changes)
        string cardName;   // the card larp runs on (Machine.Card, once a session; null: none found) and its GB
        double cardGb;
        string startLine;  // the status line's text at the start (settings for this PC, a warning)
        // The last run's end: its exit code (null: no run ended in this session, or its note dismissed), larp's last
        // "Error: " line and the run's part of crashes.log (ExitCodes.ReadCrash); when it started and its process.
        int? lastCode;
        string lastError = "", lastCrash = "";
        DateTime runStarted;
        int runPid;

        // The screenshots: no first-start questions, no update check, never activated.
        public static bool Quiet;
        protected override bool ShowWithoutActivation { get { return Quiet; } }

        public static readonly string Version = Assembly.GetExecutingAssembly().GetName().Version.ToString(2);

        // In pixels of a 96-DPI screen: the sidebar, the widest a page gets, the help column, the room around a page.
        const int SideW = 232, MaxW = 632, HelpW = 490, PadW = 24;

        public MainForm()
        {
            opts = Settings.Options(Settings.ExtraResolutions(store));
            Text = "dilih-stable " + Version;
            FormBorderStyle = FormBorderStyle.Sizable;
            StartPosition = FormStartPosition.Manual;
            AutoScaleMode = AutoScaleMode.None;
            BackColor = Theme.Back;
            Icon mark = Theme.AppIcon();
            if (mark != null) Icon = mark;
            // The first start's console-defaults question (ConsolePresets.FirstRun), decided before anything is seeded or
            // read: a player with settings from before is not asked.
            string larpAt = Settings.LarpExe();
            askDefaults = ConsolePresets.FirstRun(store, larpAt != null && Seed.FromBefore(Settings.IniFile(store, larpAt)));
            SeedUserFolder();
            Pull();
            // The theme picked (Settings > Advanced: Theme, Accent colour; F10 may have changed it in settings.ini), before
            // anything is made in its colours.
            if (Theme.Use(Settings.Value(store, opts, "theme"), Settings.Value(store, opts, "accent"))) { Theme.Load(); BackColor = Theme.Back; }
            // Once (1.4): the old launcher's 30 fps cap becomes 60, after settings.ini was read (F10 may have saved it
            // there), and written back to it. Every other setting of the player's carries over as it was.
            bool reset = Defaults.ResetOnce(store, opts).Count > 0;
            string set = Recommended.ApplyIfNew(store);
            cardName = Machine.Card(out cardGb);
            Coherent.Notes(opts, cardName, cardGb, MfgUnlocker.On(store), Coherent.FgUnlocker(store));
            SaveStore();
            if (reset || set != null) Push();
            string warning = Machine.Warning();
            startLine = set != null && warning.Length > 0 ? set + " " + warning : set ?? (warning.Length > 0 ? warning : null);
            Build();
            FitToScreen();
            // The last size, place and maximised state (Placement), held to the display it was on.
            Rectangle? saved = Restored();
            if (saved != null)
            {
                Bounds = saved.Value;
                restored = true;
                if (store.Get(Placement.MaxKey, "") == "1") WindowState = FormWindowState.Maximized;
            }
            watch.Interval = 250;
            watch.Tick += delegate { Watch(); };
            FormClosing += delegate(object sender, FormClosingEventArgs e)
            {
                if (WindowState != FormWindowState.Minimized && !Quiet)
                {
                    store.Set(Placement.Key, Placement.Save(WindowState == FormWindowState.Normal ? Bounds : RestoreBounds, Scaling.Dpi / 96f));
                    store.Set(Placement.MaxKey, WindowState == FormWindowState.Maximized ? "1" : "");
                }
                SaveStore();
                // larp writes to this launcher's pipe: the launcher stays (hidden) until the game ends.
                if (game != null) { e.Cancel = true; quitting = true; Hide(); }
            };
            Microsoft.Win32.UserPreferenceChangedEventHandler prefs = delegate { if (IsHandleCreated) BeginInvoke((MethodInvoker)Restyle); };
            Microsoft.Win32.SystemEvents.UserPreferenceChanged += prefs;
            FormClosed += delegate { Microsoft.Win32.SystemEvents.UserPreferenceChanged -= prefs; };
            Resize += delegate { Relayout(); };
            Shown += delegate { if (!Quiet) Startup(); };
        }

        // ---- the window's parts ----

        // The tabs, in the sidebar's order; each is a file of its own.
        partial void PagePlay();
        partial void PageSystem();
        partial void PageSettings();
        partial void PageAddons();
        partial void PageSaves();
        partial void PageConsole();

        // The footer every tab has: the status line, Prepare shaders and Play (a newer release: the banner on Play).
        Area footer;
        Button playButton, prepareButton;
        Chip github;
        // The newest release when it is newer than this one (null: none, or not asked yet).
        Updates.Release newer;

        // Makes every control for the scaling, text size and colours now (again after any of them changed).
        void Build()
        {
            building = true;
            SuspendLayout();
            List<Control> old = new List<Control>();
            foreach (Control c in Controls) old.Add(c);
            Controls.Clear();
            foreach (Control c in old) c.Dispose();
            panels.Clear(); tabs.Clear(); refreshers.Clear(); Flows.Widths.Clear();
            BackColor = Theme.Back;
            sidebar = new Area(Theme.Back, true);
            content = new PagePanel();
            content.BackColor = Theme.Base;
            content.AutoScroll = true;
            content.HandleCreated += delegate { Theme.DarkScroll(content); };
            ((PagePanel)content).Fit += delegate { if (!laying && IsHandleCreated) BeginInvoke((MethodInvoker)Relayout); };
            help = new HelpPane();
            help.Resized += delegate { Relayout(); };
            logo = new LogoBox();
            brand = Theme.Label("dilih-stable", Theme.Brand, Theme.Text);
            versionLabel = Theme.Label(Version, Theme.Figures, Theme.Faint);
            devMark = Theme.Label("DEVELOPER MODE", Theme.Strong, Theme.Bad);
            devMark.AutoSize = false; devMark.TextAlign = ContentAlignment.MiddleCenter; devMark.Cursor = Cursors.Hand;
            devMark.Click += delegate { ShowTab("Settings"); ShowSettings("Advanced"); };
            // The public repository (no other link: the community server has no address in the launcher or the README).
            // Drawn as the tab shown is, always (1.4 test: a bare word read as a label).
            github = new Chip("GitHub");
            github.Current = true;
            github.AccessibleRole = AccessibleRole.Link; github.AccessibleDescription = "Opens the project's page in the browser.";
            github.Picked += delegate { OpenUrl("https://github.com/" + Updates.Repo); };
            sidebar.Controls.AddRange(new Control[] { logo, brand, versionLabel, devMark, github });

            footer = new Area(Theme.Base, false);
            footer.Rules = new int[] { 0 };
            status = new Label();
            status.Font = Theme.Small; status.ForeColor = Theme.Dim; status.BackColor = Color.Transparent; status.UseMnemonic = false;
            status.TextAlign = ContentAlignment.MiddleLeft; status.AutoEllipsis = true;
            ToolTip whole = new ToolTip();
            status.TextChanged += delegate { whole.SetToolTip(status, status.Text); };
            prepareButton = Theme.Button("Prepare shaders", ButtonKind.Ghost);
            prepareButton.Click += delegate { Precompile(false, null); };
            EventHandler prepareHelp = delegate { help.Set("Prepare shaders", "Translates the game's shaders and makes the pipelines now, with a progress bar, checking every one. Play does this by itself when something changed."); };
            prepareButton.MouseEnter += prepareHelp;
            prepareButton.Enter += prepareHelp;   // and reached with Tab (1.4 review)
            playButton = Theme.Button("Play", true);
            ((FlatButton)playButton).PlayMark = true;
            playButton.Click += delegate { Play(); };
            footer.Controls.AddRange(new Control[] { status, prepareButton, playButton });

            Controls.Add(content);
            Controls.Add(help);
            Controls.Add(footer);
            Controls.Add(sidebar);
            PagePlay();
            PageSystem();
            PageSettings();
            PageAddons();
            PageSaves();
            PageConsole();
            PageVise();   // last: not in the sidebar, so Ctrl+1 to Ctrl+6 stay the sidebar's tabs
            refreshers.Add(delegate
            {
                playButton.Enabled = !busy && Settings.LarpExe() != null;
                prepareButton.Enabled = !busy && Settings.LarpExe() != null;
                playButton.Text = game != null ? "Playing" : precompiling != null ? "Preparing" : "Play";
            });
            ResumeLayout();
            building = false;
            DevShown();
            Values();
            int shown = tabs.FindIndex(t => t.Name == store.Get("tab", "Play"));
            ShowTab(shown < 0 ? 0 : shown);
            Busy(busy);
            AcceptButton = playButton;
            ShortcutTips();
            if (status.Text.Length == 0) status.Text = startLine ?? ReadyLine();
        }

        // What the status line says when nothing else is to be said.
        string ReadyLine()
        {
            if (Settings.LarpExe() == null) return "larp.exe is not beside this launcher (nor in a bin folder beside it).";
            if (!File.Exists(store.Get("game_exe", ""))) return "Pick the game first: Settings > Game & Folders, or Play asks.";
            return "Ready to play: Play prepares the shaders first.";
        }

        // A tab: its page (a title, a line about it, then `parts`) and its entry in the sidebar. `top`: a part fixed over
        // the page (the Settings tab's page strip), null: none.
        Stack AddTab(string name, string about, bool withHelp, Func<string> meta, Action shown, params Control[] parts)
        {
            Stack body = new Stack(Theme.Base);
            body.Gap = 14;
            if (name != null && about != null)
            {
                Label head = Theme.Label(name, Theme.Title, Theme.Text);
                Label line = Theme.Label(about, Theme.Small, Theme.Dim);
                body.Add(head, line);
                body.Gap = 14;
            }
            body.Add(parts);
            body.Visible = false;
            content.Controls.Add(body);
            // A tab without the help card: its buttons' help as tooltips (as 1.3.4).
            if (!withHelp) foreach (Control c in parts) Tips(c);
            NavButton nav = new NavButton(name);
            Tab t = new Tab { Name = name, Body = body, Nav = nav, Meta = meta, Shown = shown, Help = withHelp };
            tabs.Add(t);
            nav.Picked += delegate { ShowTab(tabs.IndexOf(t)); };
            sidebar.Controls.Add(nav);
            return body;
        }

        void ShowTab(string name) { int at = tabs.FindIndex(t => t.Name == name); if (at >= 0) ShowTab(at); }

        void ShowTab(int at)
        {
            if (tabs.Count == 0) return;
            current = Math.Max(0, Math.Min(tabs.Count - 1, at));
            for (int n = 0; n < tabs.Count; n++)
            {
                tabs[n].Body.Visible = n == current;
                tabs[n].Nav.Current = n == current || tabs[n].Name == tabs[current].Under;
                if (tabs[n].Top != null) tabs[n].Top.Visible = n == current;
            }
            help.Set(tabs[current].Name, HelpPane.Hint);
            store.Set("tab", tabs[current].Name);
            content.AutoScrollPosition = Point.Empty;
            if (tabs[current].Shown != null) tabs[current].Shown();
            Relayout();
        }

        int Px(int pixels) { return Theme.S(pixels); }

        // Every part placed for the window's size now: the sidebar; then, right of it, the tab's fixed strip (if any), its
        // page (scrolling), its help (a column beside the page on a wide window, else docked under it)
        // and the footer.
        void Relayout()
        {
            if (building || laying || content == null || tabs.Count == 0) return;
            laying = true;
            try
            {
                int w = ClientSize.Width, h = ClientSize.Height, side = Px(SideW);
                sidebar.SetBounds(0, 0, side, h);
                int navH = Math.Max(Px(36), Theme.Body.Height + Px(16)), y = Px(24);
                logo.SetBounds(Px(28), y, Px(26), Px(26));
                brand.Location = new Point(Px(64), y + (Px(26) - brand.PreferredHeight) / 2);
                versionLabel.Location = new Point(brand.Right + Px(8), y + (Px(26) - versionLabel.PreferredHeight) / 2 + 1);
                sidebar.Rules = new int[] { 72 };
                y = Px(96);
                foreach (Tab t in tabs) { if (t.Under != null) continue; t.Nav.SetBounds(Px(16), y, side - Px(32), navH); y += navH + Px(4); }
                int linkH = Theme.Body.Height + Px(16);
                github.SetBounds(Px(16), h - Px(20) - linkH, side - Px(32), linkH);
                devMark.SetBounds(Px(16), github.Top - devMark.PreferredHeight - Px(12), side - Px(32), devMark.PreferredHeight + Px(4));

                Tab shown = tabs[current];
                int region = Math.Max(Px(200), w - side), pad = Px(PadW);
                int avail = Math.Max(Px(200), region - 2 * pad - SystemInformation.VerticalScrollBarWidth);
                bool column = shown.Help && avail >= Px(MaxW) + Px(HelpW) + pad;
                // A tab without help (Add-ons, Saves, System) may use the help column's room too: its cards side by side.
                int bodyW = shown.Help ? Math.Min(Px(MaxW), column ? avail - Px(HelpW) - pad : avail) : Math.Min(avail, Px(MaxW + PadW + HelpW));
                int total = bodyW + (column ? pad + Px(HelpW) : 0), x0 = pad + Math.Max(0, (avail - total) / 2);

                // The footer: the status line, Prepare shaders, Play.
                int footerH = Math.Max(Px(72), Flows.ButtonH + Px(30)), playW = Math.Max(Px(168), ButtonRow.Natural(playButton) + Px(40)), playH = Math.Max(Px(44), Flows.ButtonH + Px(8));
                footer.SetBounds(side, h - footerH, region, footerH);
                playButton.SetBounds(x0 + total - playW, (footerH - playH) / 2, playW, playH);
                int prepW = ButtonRow.Natural(prepareButton) + Px(8);
                prepareButton.SetBounds(playButton.Left - Px(16) - prepW, (footerH - Flows.ButtonH) / 2, prepW, Flows.ButtonH);
                status.SetBounds(x0, 0, Math.Max(Px(40), prepareButton.Left - Px(12) - x0), footerH);

                int bottom = h - footerH - Px(8);
                // The fixed strip over the page.
                int top = 0;
                if (shown.Top != null) { int th = Flows.Place(shown.Top, side + x0, Px(16), bodyW); top = Px(16) + th + Px(4); }
                help.Visible = shown.Help;
                int pageBottom = bottom;
                if (shown.Help && !column)
                {
                    help.Column = false;
                    help.Width = bodyW;
                    int hh = help.Height;
                    help.SetBounds(side + x0, bottom - hh, bodyW, hh);
                    pageBottom = help.Top - Px(12);
                }
                content.SetBounds(side, top, region, Math.Max(Px(40), pageBottom - top));
                // The page never scrolls sideways: it is laid out to the panel's width, so a sideways offset left from
                // a layout of another size (a window made smaller, a control scrolled into view) is taken back.
                if (content.AutoScrollPosition.X != 0) content.AutoScrollPosition = new Point(0, -content.AutoScrollPosition.Y);
                Point scroll = content.AutoScrollPosition;
                Flows.Place(shown.Body, x0, Px(20) + scroll.Y, bodyW);
                if (shown.Help && column)
                {
                    // As tall as its text, at most the room down to the footer (it scrolls inside beyond that).
                    // Its top level with the page's first card (Play's settings, a Settings page's first rows), not
                    // with the page's title (owner 12-12).
                    help.Column = true;
                    help.Width = Px(HelpW);
                    int at = top + Px(20) + FirstCard(shown.Body);
                    int room = Math.Max(Px(120), bottom - at);
                    help.SetBounds(side + x0 + bodyW + pad, at, Px(HelpW), Math.Min(room, Math.Max(Px(80), help.Natural)));
                    help.BringToFront();
                }
            }
            finally { laying = false; }
        }

        // Where the first card of `body` starts, from the body's top (0: none): a card on a card's surface, a row of
        // cards, or a panel of settings rows.
        static int FirstCard(Stack body)
        {
            int at;
            return Card(body, out at) ? at : 0;
        }

        // A Settings page is a stack in the tab's stack: looked into, as far down as the first card.
        static bool Card(Stack s, out int at)
        {
            at = 0;
            foreach (Control c in s.Controls)
            {
                if (!s.Showing(c) || !c.Visible) continue;
                if (c is CardStack || c is Card || c is Columns || c is OptionsPanel) { at = Math.Max(0, c.Top); return true; }
                int inner;
                if (c is Stack && Card((Stack)c, out inner)) { at = Math.Max(0, c.Top) + inner; return true; }
            }
            return false;
        }

        // The size it opens at (Placement.Default): the layout's own, the page and its help column side by side and
        // Play's rows and status whole, at the display's scaling and Windows' text size, within 85% of the working area
        // of the display with the mouse, centred there; never smaller than what still shows a page. (1.4 layout pass:
        // it was 920 x 760 at 100%, the help under the page, within 90%.)
        void FitToScreen()
        {
            Rectangle work = Screen.FromPoint(Cursor.Position).WorkingArea;
            Size want = new Size(Px(SideW + 3 * PadW + MaxW + HelpW) + SystemInformation.VerticalScrollBarWidth, Px(880));
            MinimumSize = Least(work);
            Bounds = Placement.Default(work, want, MinimumSize);
        }

        // The smallest window at this scaling, held to the working area `work` (FitToScreen and a display change alike).
        Size Least(Rectangle work) { return new Size(Math.Min(Px(640), work.Width), Math.Min(Px(460), work.Height)); }

        // The saved placement at this scaling (null: none, or on no display now).
        bool restored;   // the window opened at a saved placement
        Rectangle? Restored()
        {
            return Placement.Restore(store.Get(Placement.Key, ""), Scaling.Dpi / 96f, Array.ConvertAll(Screen.AllScreens, x => x.WorkingArea), MinimumSize);
        }

        // Background work's results for the window's thread, kept until the window has a handle (UiQueue.cs).
        UiQueue ui;
        UiQueue Ui { get { if (ui == null) ui = new UiQueue(this); return ui; } }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Ui.Flush();
            Theme.DarkFrame(Handle);
            // The display the window opened on may have another scaling than the main one.
            float dpi = Scaling.DpiOf(Handle);
            if (Math.Abs(dpi - Scaling.Dpi) > 0.5f)
            {
                Scaling.Dpi = dpi; Theme.Load(); Build();
                // A restored placement stays (1.4 review: it was replaced by the default size), at this scaling.
                FormWindowState state = WindowState;
                FitToScreen();
                Rectangle? saved = restored ? Restored() : null;
                if (saved != null) { WindowState = FormWindowState.Normal; Bounds = saved.Value; WindowState = state; }
            }
        }

        [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }

        // Moved to a display of another scaling: everything made again at its scaling, at the size Windows suggests.
        protected override void WndProc(ref Message m)
        {
            if (m.Msg == 0x02E0 && !Scaling.Fixed)   // WM_DPICHANGED
            {
                Scaling.Dpi = (int)((long)m.WParam & 0xFFFF);
                Theme.Load();
                Build();
                Rect r = (Rect)Marshal.PtrToStructure(m.LParam, typeof(Rect));
                // Held to the display it is moving to, as FitToScreen (1.4 review: unclamped it could be larger).
                MinimumSize = Least(Screen.FromRectangle(Rectangle.FromLTRB(r.Left, r.Top, r.Right, r.Bottom)).WorkingArea);
                SetBounds(r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top);
                m.Result = IntPtr.Zero;
                return;
            }
            base.WndProc(ref m);
        }

        // Windows' text size or High Contrast changed, or the Theme or Accent colour row: the fonts and colours again.
        void Restyle()
        {
            float text = Scaling.TextScale();
            bool contrast = Theme.WindowsHighContrast();
            bool picked = Theme.Use(Settings.Value(store, opts, "theme"), Settings.Value(store, opts, "accent"));
            if (Math.Abs(text - Scaling.Text) < 0.01f && contrast == Theme.WindowsContrast && !picked) return;
            // The status line's text stays (its colour follows the new palette).
            string said = status != null ? status.Text : "";
            bool warned = status != null && status.ForeColor == Theme.Warn;
            Scaling.Text = text;
            Theme.Load();
            Theme.DarkFrame(Handle);
            Build();
            if (said.Length > 0) Say(said, warned);
        }

        // ---- the status line, the store, settings.ini ----

        // A line in the status line; `warn`: in the warning colour.
        void Say(string text, bool warn)
        {
            if (status == null) return;
            status.Text = text ?? "";
            status.ForeColor = warn ? Theme.Warn : Theme.Dim;
        }
        void Say(string text) { Say(text, false); }

        // launcher.ini written; a failure is said (1.4: failed writes are reported).
        void SaveStore()
        {
            if (!store.Save()) Say("Your launcher settings could not be saved (" + Path.Combine(Store.Dir, "launcher.ini") + "): " + store.Error, true);
        }

        // The game's settings.ini, read into the rows / written from them (nothing without larp.exe).
        void Pull() { string larp = Settings.LarpExe(); if (larp != null) Settings.Pull(store, opts, Settings.IniFile(store, larp)); }

        void Push()
        {
            // What this card runs in place of a choice it cannot run: said once per text, nothing changed.
            string says = Coherent.Says(store, cardName);
            // The MFG Unlocker row or button, or LARP_FG_UNLOCKER in Further switches, may have changed what this card's
            // frame generation notes say.
            Coherent.Notes(opts, cardName, cardGb, MfgUnlocker.On(store), Coherent.FgUnlocker(store));
            if (says.Length > 0 && says != cardSaid) Say(says);
            cardSaid = says;
            string larp = Settings.LarpExe();
            if (larp == null) return;
            string ini = Settings.IniFile(store, larp), failed = Settings.Push(store, opts, ini);
            if (failed != null) Say("The game's settings.ini could not be written (" + ini + "): " + failed, true);
        }

        // After a row's new value (an options panel's `changed`): settings.ini, the mode, every page again.
        void Changed()
        {
            if (store.Error != null) Say("Your launcher settings could not be saved: " + store.Error, true);
            Push();
            ModeShown();
            Fill();
            // A new theme or accent: every control made again in its colours (at once, no restart), once the row that
            // changed is done with its own event.
            if (IsHandleCreated && (Settings.Value(store, opts, "theme") != Theme.Preset || Settings.Value(store, opts, "accent") != Theme.AccentName))
                BeginInvoke((MethodInvoker)Restyle);
        }

        void Fill()
        {
            foreach (OptionsPanel p in panels) p.Fill();
            Values();
            foreach (Action a in refreshers) a();
            Relayout();
        }

        // What each tab is set to, short, beside its entry in the sidebar.
        void Values() { foreach (Tab t in tabs) t.Nav.Meta = t.Meta == null ? "" : t.Meta(); }

        // While larp runs (the game or a precompile) nothing is changed here: the game's F10 menu owns settings.ini.
        // The pages can still be looked through.
        void Busy(bool on)
        {
            busy = on;
            foreach (Tab t in tabs) if (t.Name != "Play" && t.Name != "Console") t.Body.Enabled = !on;
            foreach (Action a in refreshers) a();
        }

        // A button: its text in the help while the mouse or the keyboard is on it.
        Button Do(string text, Action act, string about) { return Do(text, act, about, ButtonKind.Secondary); }

        // Do()'s buttons and their help, for the tooltips of a tab without the help card (AddTab).
        readonly Dictionary<Control, string> doHelp = new Dictionary<Control, string>();
        readonly ToolTip buttonTips = new ToolTip();

        void Tips(Control c)
        {
            string about;
            if (doHelp.TryGetValue(c, out about)) buttonTips.SetToolTip(c, about);
            foreach (Control child in c.Controls) Tips(child);
        }

        // The tooltip a button has (null: none), for the tests.
        public string TipOf(Control c) { string t = buttonTips.GetToolTip(c); return t.Length == 0 ? null : t; }

        Button Do(string text, Action act, string about, ButtonKind kind)
        {
            Button b = Theme.Button(text, kind);
            if (about != null) doHelp[b] = about;
            b.Height = Flows.ButtonH;
            // A screen reader reads the button's text (it follows the text when that changes) and this after it.
            b.AccessibleDescription = Speak.First(about);
            EventHandler say = delegate { help.Set(text, about); };
            b.MouseEnter += say;
            b.Enter += say;
            b.Click += delegate { act(); };
            return b;
        }

        // A row of buttons.
        static ButtonRow Buttons(params Control[] buttons)
        {
            ButtonRow r = new ButtonRow();
            r.Controls.AddRange(buttons);
            return r;
        }

        // ---- the first start ----

        // Looks for the game before any dialog, then asks at most one question (and, once, whether to check for updates at
        // each start): bring things over from an older
        // version (when one is beside this one), else the game's .exe when it was not found.
        void Startup()
        {
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher (nor in a bin folder beside it).", true); return; }
            CpuLevel.Warm(larp);   // larp.exe or larp-avx2.exe for Play (CpuLevel.cs), asked off this thread
            if (!File.Exists(store.Get("game_exe", "")))
            {
                string found = GameFinder.Find(Settings.Root(larp));
                if (found != null) { store.Set("game_exe", found); SaveStore(); Say("Found the game: " + found); Fill(); }
            }
            // Said on the status line, not in a window of its own: at most one question a start (1.4 test).
            if (seededSaves != null) { Say(seededSaves); Store.Note(seededSaves); seededSaves = null; }
            List<string> tidied = Relocate.Tidy(Settings.Root(larp), Application.ExecutablePath, DateTime.Now);
            if (tidied.Count > 0)
            {
                Say("Program files of an older version that this one no longer uses were deleted: " + string.Join(", ", tidied.ToArray()) + ".");
            }
            string source;
            bool asked = Relocate.Ask(this, store, Settings.Root(larp), delegate(string said) { Say(said); }, Carried);
            if (asked) { /* the start's one question was the data folder's */ }
            else if (CarryOver.ShouldAsk(store, CarryOver.Here(), out source)) CarryOver.FirstStart(this, store, Carried);
            else if (askDefaults && store.Get(ConsolePresets.Key, "").Length == 0) PickDefaults(true);
            else if (!File.Exists(store.Get("game_exe", ""))) PickGame();
            FindPads();
            // Asked once, at the first start (owner 12-12): no request to GitHub before a Yes.
            if (Updates.Unanswered(store))
            {
                Updates.Answer(store, Ask.Choose(this, "Updates", Updates.AskText, 1, "Yes", "No"));
                Fill();
            }
            if (Updates.Wanted(store)) CheckForUpdate();
            else Store.Note("update check at start: off (" + Updates.Why(store) + "), nothing asked");
        }

        // The data folder made from this install's data\ where it lacks something (Seed.Data): at the start and at each
        // Play. The install's own (the default) gets the default settings.ini and an empty saves folder when it has none
        // (the package has no data\); a Data folder chosen elsewhere, or 1.4.0's in the user
        // folder, gets the install's saves (when it has none) and settings.ini. What it did goes into the launcher's log; copied saves are also said once, at the first start.
        string seededSaves;
        void SeedUserFolder()
        {
            string larp = Settings.LarpExe();
            if (larp == null || Quiet) return;   // (the screenshots: nothing written)
            Seed.Result r;
            try { r = Seed.Data(Path.Combine(Settings.Root(larp), "data"), Settings.DataDir(store), Seed.BuiltInIni()); }
            catch (Exception e) { Store.Note("the data folder could not be made from the install: " + e.Message); return; }
            foreach (string line in r.Lines) Store.Note(line);
            if (r.Saves > 0) seededSaves = r.Lines[0];
        }

        // The saves and settings.ini copied out of the install (Saves.AutoBackUp, #427): once a day at Play and before
        // Update & Restart. A failure is logged and stops neither: both leave the saves as they are.
        void AutoBackUp(string why)
        {
            if (Quiet) return;
            try
            {
                string to = Saves.AutoBackUp(Saves.In(Settings.DataDir(store)), Saves.BackupsDir, DateTime.Now, why, Saves.AutoKept);
                if (to != null) Store.Note("saves backed up (" + why.Replace('-', ' ') + "): " + to);
            }
            catch (Exception e) { Store.Warn("the saves could not be backed up (" + why.Replace('-', ' ') + ")", e); }
        }

        partial void CheckForUpdate();
        partial void FindPads();
        partial void ModeShown();

        // After a carry-over: the carried settings.ini into the rows, the folders, and what came over.
        void Carried(string said)
        {
            if (store.Get(ConsolePresets.Key, "").Length == 0) store.Set(ConsolePresets.Key, ConsolePresets.Kept);
            // A cache brought over: the next Prepare that Play starts makes what you use first.
            Prepare.UsedFirstNext(store);
            Pull(); SaveStore(); Fill(); Say(said);
        }

        // ---- the console defaults (ConsolePresets) ----

        bool askDefaults;   // the first start's console-defaults question is due (ConsolePresets.FirstRun)

        // The console defaults, a button each (the card's console first); `first`: the first start's question, where Keep
        // my settings (or closing it) is remembered so it is not asked again.
        void PickDefaults(bool first)
        {
            string larp = Settings.LarpExe();
            string ini = larp == null ? null : Settings.IniFile(store, larp);
            ConsolePreset picked;
            using (DefaultsForm f = new DefaultsForm(cardName, cardGb, first, ConsolePresets.Current(store, opts, cardGb, ini)))
            {
                if (Ask.Preview != null) { Ask.Preview(f); return; }
                f.ShowDialog(this);
                picked = f.Picked;
            }
            if (picked == null)
            {
                if (store.Get(ConsolePresets.Key, "").Length == 0) store.Set(ConsolePresets.Key, ConsolePresets.Kept);
                SaveStore();
                return;
            }
            string said = ConsolePresets.Apply(store, picked, cardGb, ini);
            SaveStore();
            Push();
            Pull();
            Fill();
            Say(said, said.StartsWith("The game's settings.ini could not", StringComparison.Ordinal));
        }

        // The game's executable itself (larp is given the file: game.exe or game_scarlett_master.exe). Never larp's own
        // programs, nor a file of this package.
        void PickGame()
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = "Your own copy of the game: its .exe";
                d.Filter = "Programs (*.exe)|*.exe";
                string now = store.Get("game_exe", "");
                if (now.Length > 0 && Directory.Exists(Path.GetDirectoryName(now))) d.InitialDirectory = Path.GetDirectoryName(now);
                if (d.ShowDialog(this) != DialogResult.OK) return;
                string larp = Settings.LarpExe();
                string refused = GameFinder.Refuse(d.FileName, larp == null ? null : Settings.Root(larp));
                if (refused != null) { Ask.Tell(this, "Game", refused); return; }
                // A wrong file or a half-copied game otherwise shows only as a failed start.
                string missing = Settings.MissingGameFiles(d.FileName);
                if (missing.Length > 0 && !Ask.Show(this, new Question { Title = "Game folder", Warning = true,
                        Does = "This doesn't look like the game's folder, or the game is not fully copied: " + missing + " is missing beside " + Path.GetFileName(d.FileName) + ".",
                        Why = "Pick the game's own .exe (game.exe or game_scarlett_master.exe) in the folder that also holds shaders.rpf.",
                        Go = "Use this file anyway", Stay = "Pick another" })) return;
                store.Set("game_exe", d.FileName);
                SaveStore();
                Fill();
            }
        }

        // ---- Developer mode (DEV=1 in Further switches) ----

        partial void DevBoxShown(bool on);
        partial void SettingsPage(string name);

        // The Settings tab's page `name` shown (Game, Display, ... Advanced).
        void ShowSettings(string name) { SettingsPage(name); Relayout(); }

        // Developer mode turned on or off: written into Further switches (one place: Settings.Dev reads it), asked first
        // when turning it on.
        void DevMode(bool on)
        {
            if (Settings.DevWarns(Settings.Dev(store), on) && !Ask.Show(this, new Question
                {
                    Title = "Developer mode", Warning = true,
                    Does = "Lets test switches typed into Further switches take effect that are known to break the picture or crash the game (LARP_DEV=1). Every setting can be chosen without it.",
                    Why = "For testing only. Bug reports from Developer mode may not be looked at.",
                    Changes = "Adds DEV=1 to Further switches.",
                    Undo = "Turn it off again (the box on Settings > Advanced, or Turn off on the Play tab).",
                    Go = "Turn Developer mode on", Stay = "Cancel"
                }))
            {
                DevShown();
                return;
            }
            store.Set("extra", Settings.WithDev(store.Get("extra", ""), on));
            SaveStore();
            DevShown();
            Fill();
            Say(on ? "Developer mode on: test switches known to break the game take effect (testing only)." : "Developer mode off.");
        }

        // The red mark above Play and the box, as Further switches say (Settings.Dev).
        void DevShown()
        {
            bool on = Settings.Dev(store);
            DevBoxShown(on);
            if (devMark != null) devMark.Visible = on;
        }

        // ---- the NVIDIA shader heap ----

        // `larp nvprofile` (exit 0 set, 1 failed, 2 needs administrator rights, 3 nothing to do here; -1 not run,
        // also when Windows' question about the rights was cancelled; -2 no end within 60 s, left running), off
        // this thread so the window stays alive; then `then` with the code, on this thread. It reads larp.exe's
        // own path only (not the working folder), which is still set to larp.exe's folder for both ways of starting.
        void Nvprofile(string larp, bool elevated, Action<int> then)
        {
            Busy(true);
            Say("Setting NVIDIA shader heap…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                int code = -1;
                string refused = null;
                try
                {
                    ProcessStartInfo i = new ProcessStartInfo(larp, "nvprofile");
                    i.UseShellExecute = elevated; i.CreateNoWindow = true; i.WindowStyle = ProcessWindowStyle.Hidden;
                    i.WorkingDirectory = Path.GetDirectoryName(larp);
                    // With runas, Start returns once Windows' question is answered: the 60 s are larp's own. As
                    // administrator only the program this version came with (AdminRun).
                    if (elevated) code = AdminRun.Start(i, 60000, out refused);
                    else
                    {
                        AdminRun.NoVise(i);
                        using (Process p = Process.Start(i)) { if (p != null) code = p.WaitForExit(60000) ? p.ExitCode : -2; }
                    }
                }
                catch (Exception ex) { Store.Warn("larp nvprofile was not started (the rights refused, or it failed)", ex); }   // Win32Exception 1223: the rights were refused; any other: not started
                try { BeginInvoke((MethodInvoker)delegate { Busy(false); Say(""); if (refused != null) Ask.Tell(this, "NVIDIA shader heap", refused + "\n\nUnpack this version's package again into its folder (your data\\ and cache\\ stay), then try again."); then(code); }); }
                catch (InvalidOperationException) { }   // the window closed meanwhile
            });
        }

        static Question HeapQuestion()
        {
            return new Question
            {
                Title = "NVIDIA shader heap",
                Does = "Puts a larger shader heap into larp's NVIDIA driver profile.",
                Why = "At the driver's 512 MB default the game can crash with \"device removed\".",
                Changes = "One setting in larp's own profile of the NVIDIA driver; nothing else of the driver or Windows.",
                Admin = true,
                Undo = "NVIDIA's driver puts it back with a clean install or a reset of its profiles.",
                Go = "Set shader heap", Stay = "Not now"
            };
        }

        // nvprofile, and where it needs administrator rights (2) the question, then nvprofile with them. `then` gets the
        // last code and whether the player was asked.
        void NvprofileAsking(string larp, Action<int, bool> then)
        {
            Nvprofile(larp, false, delegate(int code)
            {
                if (code != 2) { then(code, false); return; }
                if (!Ask.Show(this, HeapQuestion())) { then(code, true); return; }
                Nvprofile(larp, true, delegate(int with) { then(with, true); });
            });
        }

        // System > NVIDIA shader heap's Set button: asks again whatever was answered before.
        public void ShaderHeap()
        {
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher."); return; }
            larp = CpuLevel.ChooseNow(store, larp).Exe;   // the driver profile names the program Play starts
            NvprofileAsking(larp, delegate(int code, bool asked)
            {
                Heap(code, asked);
                Say(code == 0 && !asked ? "NVIDIA shader heap: set already." : code == 3 ? "NVIDIA shader heap: nothing to set here (not an NVIDIA driver)." : HeapSaid(code, asked));
                if (asked && code != 0) Ask.Tell(this, "NVIDIA shader heap", HeapSaid(code, asked));
                Fill();
            });
        }

        // Whether Play runs `larp nvprofile` first: on an NVIDIA card, or when no card was found (larp then says 3,
        // nothing to do). It is quick (one line) and run before every Play: a driver's clean install or a profile
        // reset takes the setting away, and larp's own try at each start cannot write it without the rights.
        public static bool HeapCheck(string card)
        {
            if (card == null) return true;
            foreach (string n in new string[] { "NVIDIA", "GeForce", "RTX", "GTX", "Quadro", "TITAN" })
                if (card.IndexOf(n, StringComparison.OrdinalIgnoreCase) >= 0) return true;
            return false;
        }

        // After `larp nvprofile` before Play (exit 0 set, 1 failed, 2 needs administrator rights, 3 nothing to do
        // here, -1 not run, -2 no end within 60 s): whether the player is asked for the rights. Asked once: after a
        // No (or Windows' own question cancelled, or a failure after Yes) `heap` is "declined <code>" and Play goes
        // on without asking; System > NVIDIA shader heap asks again.
        public static bool HeapAskNow(int code, string heap) { return code == 2 && !HeapDeclined(heap); }

        // Whether `heap` keeps a No: "declined <code>", or "declined" as the 1.3 pre launcher wrote it.
        public static bool HeapDeclined(string heap) { return heap != null && heap.StartsWith("declined", StringComparison.Ordinal); }

        // The `heap` value kept after the code `code`, the player asked or not. Done only on 0 ("set") and 3
        // ("none": no NVIDIA driver settings). Otherwise not done, with the code: "declined <code>" after a
        // question that did not set it (No, Windows' question cancelled, a failure after Yes), kept as it is
        // while Play's check fails without asking; "failed <code>" for a failure before any question, which
        // Play's next check tries again (silently, or asking where it is 2). "set" is never kept while it fails.
        public static string HeapKept(string heap, int code, bool asked)
        {
            if (code == 0) return "set";
            if (code == 3) return "none";
            if (asked) return "declined " + code;
            if (HeapDeclined(heap)) return heap;
            return "failed " + code;
        }

        // Whether `heap` says the setting is not there (declined or failed): the Play and System pages say so.
        public static bool HeapUnset(string heap) { return HeapDeclined(heap) || (heap != null && heap.StartsWith("failed", StringComparison.Ordinal)); }

        // `heap` in words, for the run's log and the bug report's system.txt (`nvidia`: Play checks on this card).
        public static string HeapWord(string heap, bool nvidia)
        {
            if (!nvidia) return "not an NVIDIA card (not checked)";
            if (string.IsNullOrEmpty(heap)) return "not checked yet (Play checks it)";
            if (heap == "set") return "set";
            if (heap == "none") return "nothing to set (no NVIDIA driver settings)";
            string code = heap.IndexOf(' ') > 0 ? heap.Substring(heap.IndexOf(' ') + 1) : "?";
            if (HeapDeclined(heap)) return "NOT set, declined (larp nvprofile code " + code + ")";
            if (heap.StartsWith("failed", StringComparison.Ordinal)) return "NOT set, failed (larp nvprofile code " + code + ")";
            return heap;
        }

        // The run log's line for Play's shader heap step: larp nvprofile's code, whether the player was asked, and
        // the state kept.
        public static string HeapLog(int code, bool asked, string kept)
        {
            return "# NVIDIA shader heap: larp nvprofile code " + code + (asked ? ", the player was asked" : "") + "; " + HeapWord(kept, true);
        }

        // What the status line says after the shader heap step.
        public static string HeapSaid(int code, bool asked)
        {
            if (code == 0) return asked ? "NVIDIA shader heap set: the game gets the larger heap from this start on." : "";
            if (code == 3) return asked ? "NVIDIA shader heap: nothing to set here (not an NVIDIA driver)." : "";
            if (asked && (code == -1 || code == 2)) return "NVIDIA shader heap left at the driver's default (administrator rights not given). System > NVIDIA shader heap sets it.";
            if (code == 2) return "NVIDIA shader heap left at the driver's default (can crash the game). System > NVIDIA shader heap sets it.";
            if (code == -2) return "NVIDIA shader heap: larp nvprofile did not end within 60 s (precompile and play go on). System > NVIDIA shader heap tries again.";
            return "NVIDIA shader heap: not set (larp nvprofile code " + code + "; precompile and play go on). System > NVIDIA shader heap tries again.";
        }

        // The run log's shader heap line, written by Launch (null: Play did not check).
        string heapLine;

        void Heap(int code, bool asked)
        {
            string kept = HeapKept(store.Get("heap", ""), code, asked);
            if (kept != store.Get("heap", "")) { store.Set("heap", kept); SaveStore(); }
            heapLine = HeapLog(code, asked, kept);
        }

        // Before every Play on an NVIDIA card: `larp nvprofile`, which sets larp's driver profile (the larger
        // shader heap; at the driver's 512 MB the game is reported to lose its device, 0x887A0005; a 3090 did,
        // 2026-12-06) where it can without asking. Where it needs administrator rights the player is asked once
        // (HeapAskNow); the answer and any failure never hold Play back. Then `then`.
        void HeapOnce(Action then)
        {
            string larp = Settings.LarpExe();
            if (larp == null || !HeapCheck(cardName))
            {
                heapLine = "# NVIDIA shader heap: " + HeapWord("", false) + "; card: " + cardName;
                // A No or failure kept from an NVIDIA card this PC no longer uses: no mark.
                if (larp != null && HeapUnset(store.Get("heap", ""))) { store.Set("heap", ""); SaveStore(); }
                then();
                return;
            }
            larp = CpuLevel.ChooseNow(store, larp).Exe;   // the driver profile names the program Play starts
            Nvprofile(larp, false, delegate(int code)
            {
                bool ask = HeapAskNow(code, store.Get("heap", ""));
                if (!ask)
                {
                    Heap(code, false);
                    string said = HeapSaid(code, false);
                    if (said.Length > 0) Say(said);
                    then();
                    return;
                }
                if (!Ask.Show(this, HeapQuestion()))
                {
                    Heap(code, true);
                    Say(HeapSaid(code, true));
                    then();
                    return;
                }
                Nvprofile(larp, true, delegate(int with)
                {
                    Heap(with, true);
                    Say(HeapSaid(with, true));
                    Ask.Tell(this, "NVIDIA shader heap", HeapSaid(with, true));
                    then();
                });
            });
        }

        // larp.exe with `arguments` and a run's variables: only those, none taken over from the session this
        // was started in.
        static ProcessStartInfo Start(string larp, string arguments, Dictionary<string, string> env)
        {
            ProcessStartInfo i = new ProcessStartInfo(larp, arguments);
            i.UseShellExecute = false;
            i.WorkingDirectory = Settings.Root(larp);
            List<string> inherited = new List<string>();
            foreach (System.Collections.DictionaryEntry e in i.EnvironmentVariables)
                if (e.Key.ToString().StartsWith("LARP_", StringComparison.OrdinalIgnoreCase)) inherited.Add(e.Key.ToString());
            foreach (string k in inherited) i.EnvironmentVariables.Remove(k);
            foreach (KeyValuePair<string, string> p in env) i.EnvironmentVariables[p.Key] = p.Value;
            return i;
        }

        // ---- preparing shaders ----

        Process precompiling;

        // `larp precompile` with the game's switches, its progress in a window of the launcher's (Prepare.cs); then
        // `then` (null: nothing). With `ifNeeded` it returns at once when nothing changed since the last one.
        public void Precompile(bool ifNeeded, Action then)
        {
            if (game != null || precompiling != null) return;
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher (nor in a bin folder beside it)."); return; }
            string exe = store.Get("game_exe", "");
            Dictionary<string, string> env = Settings.Environment_(store, opts, larp);
            // After a new version or a Bring over, Play's first Prepare makes what you use first (Prepare.UsedFirst).
            bool usedFirst = Prepare.UsedFirst(store, then != null);
            StringBuilder args = new StringBuilder(Prepare.Args(ifNeeded, usedFirst));
            // The game's own shaders: read here and translated, nothing of them leaves this PC.
            if (File.Exists(exe))
                foreach (string name in new string[] { "shaders.rpf", Path.GetFileName(exe), "XboxBvhBuilder.dll", "amd_fidelityfx_upscaler_xbox.dll" })
                {
                    string f = Path.Combine(Path.GetDirectoryName(exe), name);
                    if (File.Exists(f)) args.Append(" \"").Append(f).Append("\"");
                }
            try
            {
                Directory.CreateDirectory(env["LARP_CACHE_DIR"]);
                precompiling = Prepare.Start(this, Start(CpuLevel.ChooseNow(store, larp).Exe, args.ToString(), env), Path.Combine(Store.LogDir, "precompile.log"), then != null, delegate(int code, bool cancelled)
                {
                    precompiling = null;
                    Busy(false);
                    Prepare.Ended(store, code, cancelled);
                    Say(cancelled ? "Preparing shaders was cancelled: the game makes what is missing itself (the next Play goes on)."
                        : code == 0 ? (usedFirst ? "Shaders are ready: what you use first; the next Play makes the rest." : "Shaders are ready.")
                        : "Preparing shaders ended with code " + code + " (the game makes what is missing itself; precompile.log in the logs folder says why).");
                    if (code == 0 && !cancelled) store.Set("shaders_ready", Version);
                    SaveStore();
                    if (then != null) then();
                });
                Busy(true);
                Say("Checking the shaders…");
            }
            catch (Exception e)
            {
                Say("larp precompile could not be started: " + e.Message, true);
                if (then != null) then();
            }
        }

        // After an update (1.4): before the first Play of a new version, the old version's translated shaders are
        // deleted (`larp clean-cache`, the rule a run's start applies a few minutes in), so they are gone before play,
        // not two minutes into it. Then `then`.
        void CleanAfterUpdate(Action then)
        {
            string larp = Settings.LarpExe();
            string played = store.Get("played_version", "");
            if (larp == null || played == Version) { then(); return; }
            Dictionary<string, string> env = Settings.Environment_(store, opts, larp);
            if (played.Length == 0 && !Directory.Exists(env["LARP_CACHE_DIR"])) { store.Set("played_version", Version); SaveStore(); then(); return; }
            // A new version with a cache from before: its first Prepare makes what you use first.
            Prepare.UsedFirstNext(store);
            Busy(true);
            Say("Deleting the shaders of the version before…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                string said = CacheClean.Run(larp, env, false);
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        Busy(false);
                        Say(said);
                        store.Set("played_version", Version);
                        SaveStore();
                        then();
                    });
                }
                catch (InvalidOperationException) { }   // the window closed meanwhile
            });
        }

        // ---- starting ----

        void Play()
        {
            if (game != null || precompiling != null || busy) return;
            HeapOnce(delegate
            {
                // Coherent.Fix (in Push) first: the precompile must run with the switches the game will get.
                Push();
                CleanAfterUpdate(delegate
                {
                    bool? ifNeeded = Prepare.Before(Settings.Value(store, opts, "precompile"), File.Exists(store.Get("game_exe", "")));
                    if (ifNeeded.HasValue) Precompile(ifNeeded.Value, Launch);
                    else Launch();
                });
            });
        }

        void Launch()
        {
            if (game != null) return;
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher (nor in a bin folder beside it).", true); return; }
            if (!File.Exists(store.Get("game_exe", ""))) { PickGame(); if (!File.Exists(store.Get("game_exe", ""))) return; }
            // A picked key file of an older version's layout (1.2/1.3's sectioned controls.ini, #414): larp would turn mouse
            // and keyboard off for it without a word. The run is given the default bindings.ini (Settings.BindingsFile),
            // the choice is cleared and the player is told (also when the Settings page was never opened).
            string oldKeys = Settings.OldBindingsPicked(store);
            if (oldKeys != null) { store.Set("bindings", ""); SaveStore(); }
            // Mouse and keyboard's bindings.ini beside larp.exe, made from the default layout the first time.
            bool madeBindings = false;
            try { madeBindings = KeyBindings.Ensure(Settings.ShippedBindings(larp)); }
            catch (Exception ex) { Store.Warn("bindings.ini could not be made from the default layout", ex); }
            // 1.4.1's keyboard fixes reach a bindings.ini made before (once; launcher.ini keymap_topup_141): the default
            // layout's new lines added where the file has no line of that name, its own lines kept as written.
            if (store.Get("keymap_topup_141", "") != "1")
            {
                try
                {
                    string keys = Settings.BindingsFile(store, opts, larp);
                    if (keys != null)
                    {
                        int added = KeyBindings.TopUpFile(keys, KeyBindings.TopUp141);
                        if (added > 0) Say("bindings.ini: " + added + " keys of 1.4.1 added (outfit tabs Tab / Q, nitrous on Shift held, the arrow keys in car minigames); your own keys are kept.");
                        store.Set("keymap_topup_141", "1");
                        SaveStore();
                    }
                }
                catch (Exception ex) { Store.Warn("bindings.ini could not be brought up to 1.4.1's keys", ex); }
            }
            // The first 1.4.1 top-up's shop lines (Tab and Q fired both shop steps in the wardrobe) taken out again where
            // they are as it wrote them (once; launcher.ini keymap_shop_141); its own flag, as players already have that one.
            if (store.Get("keymap_shop_141", "") != "1")
            {
                try
                {
                    string keys = Settings.BindingsFile(store, opts, larp);
                    if (keys != null)
                    {
                        KeyBindings.DropShop141File(keys);
                        store.Set("keymap_shop_141", "1");
                        SaveStore();
                    }
                }
                catch (Exception ex) { Store.Warn("bindings.ini's 1.4.1 shop lines could not be taken out", ex); }
            }
            SeedUserFolder();
            if (seededSaves != null) { Say(seededSaves); seededSaves = null; }
            AutoBackUp("daily");
            Dictionary<string, string> env = Settings.Environment_(store, opts, larp);
            try
            {
                Directory.CreateDirectory(env["LARP_CACHE_DIR"]);
                Directory.CreateDirectory(env["LARP_DATA_DIR"]);
                Directory.CreateDirectory(Store.LogDir);
                Push();
                // The last 8 logs are kept.
                string[] old = Directory.GetFiles(Store.LogDir, "larp-*.log");
                Array.Sort(old, StringComparer.Ordinal);
                for (int n = 0; n < old.Length - 7; n++) { try { File.Delete(old[n]); } catch (IOException) { } }
                logPath = Path.Combine(Store.LogDir, "larp-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".log");
                log = new StreamWriter(new FileStream(logPath, FileMode.Create, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete), new UTF8Encoding(false));
                log.AutoFlush = true;
                // The folders in the log (the switches' line, larp's own lines) have the Windows user name: <user>, as
                // in the bug report (issue #309).
                Func<string, string> scrub = BugReport.LineScrub();
                string arguments = Settings.Arguments(store, opts);
                List<string> parts = new List<string>();
                foreach (KeyValuePair<string, string> p in env) parts.Add(p.Key + "=" + p.Value);
                parts.Sort(StringComparer.Ordinal);
                log.WriteLine(scrub("# launcher " + Application.ProductVersion + "; display=" + Settings.Value(store, opts, "display") + " " + Settings.Value(store, opts, "window") + "; " + string.Join(" ", parts.ToArray())));
                CpuLevel.Choice cpu = CpuLevel.ChooseNow(store, larp);
                log.WriteLine(scrub("> " + cpu.Name + " " + arguments));
                log.WriteLine("# CPU build: " + cpu.Line);
                if (Settings.Dev(store)) log.WriteLine("# DEVELOPER MODE on (LARP_DEV=1): test switches known to break the game take effect; this run's problems may come from them");
                if (madeBindings) log.WriteLine(scrub("# bindings.ini made from the default layout: " + Settings.ShippedBindings(larp)));
                if (oldKeys != null) log.WriteLine(scrub("# Mouse and keys: " + oldKeys + " is an older version's key file; the default bindings.ini is given (choice cleared)"));
                if (heapLine != null) log.WriteLine(scrub(heapLine));
                heapLine = null;
                Process p2 = new Process();
                ProcessStartInfo i = Start(cpu.Exe, arguments, env);
                i.CreateNoWindow = true;
                i.RedirectStandardOutput = true; i.RedirectStandardError = true;
                i.StandardOutputEncoding = Encoding.UTF8; i.StandardErrorEncoding = Encoding.UTF8;
                p2.StartInfo = i;
                StreamWriter w = log;
                DataReceivedEventHandler on = delegate(object sender, DataReceivedEventArgs e)
                {
                    if (e.Data == null) return;
                    lock (w) { try { w.WriteLine(scrub(e.Data)); } catch (ObjectDisposedException) { } }
                };
                p2.OutputDataReceived += on;
                p2.ErrorDataReceived += on;
                runStarted = DateTime.Now;
                p2.Start();
                runPid = p2.Id;
                p2.BeginOutputReadLine(); p2.BeginErrorReadLine();
                game = p2;
                try
                {
                    string pr = Settings.Value(store, opts, "priority");
                    game.PriorityClass = pr == "high" ? ProcessPriorityClass.High : pr == "above" ? ProcessPriorityClass.AboveNormal : ProcessPriorityClass.Normal;
                }
                catch (Exception ex) { Store.Warn("the run's process priority could not be set", ex); }
                window = IntPtr.Zero;
                placed = 0;
                lastCode = null;
                Busy(true);
                if (oldKeys != null) Say(Settings.OldBindingsSaid, true);
                else Say("dilih-stable is starting. Log: " + logPath);
                watch.Start();
            }
            catch (Exception e)
            {
                Ended("larp could not be started: " + e.Message);
            }
        }

        void Ended(string text)
        {
            watch.Stop();
            if (game != null) { try { game.Dispose(); } catch (Exception) { } game = null; }
            if (log != null) { lock (log) { log.Dispose(); } log = null; }
            window = IntPtr.Zero;
            if (quitting) { Application.Exit(); return; }
            // What the F10 menu changed in this run shows in the rows.
            Pull();
            SaveStore();
            Busy(false);
            Fill();
            // F10's Menu theme or accent changed in this run: the launcher's too.
            Restyle();
            Say(text, lastCode.HasValue && lastCode.Value != 0);
            // Back from the taskbar (Minimised while playing); a maximised window stays so.
            if (WindowState == FormWindowState.Minimized) WindowState = FormWindowState.Normal;
            // After an error the Play page says what it means.
            if (lastCode.HasValue && lastCode.Value != 0) ShowTab("Play");
            Activate();
        }

        // The last "Error: ..." line larp wrote ("" if none).
        string LastError()
        {
            try
            {
                // Its output read to the end, but never a hang of the window's thread (1.4 review): 5 s at most.
                if (!game.WaitForExit(5000)) Store.Warn("larp's output was not read to the end within 5 s; its last error line may be missing");
                return ExitCodes.LastError(logPath);
            }
            catch (Exception) { return ""; }
        }

        // larp's crashes.log, beside the game's settings.ini (null: no larp.exe).
        string CrashesFile()
        {
            string larp = Settings.LarpExe();
            return larp == null ? null : Path.Combine(Path.GetDirectoryName(Settings.IniFile(store, larp)), "crashes.log");
        }

        // ---- while the game runs (every 250 ms) ----

        void Watch()
        {
            if (game == null) return;
            if (game.HasExited)
            {
                int code = 0;
                try { code = game.ExitCode; } catch (InvalidOperationException) { }
                lastCode = code;
                lastError = code != 0 ? LastError() : "";
                lastCrash = code != 0 ? ExitCodes.ReadCrash(CrashesFile(), runStarted, runPid) : "";
                Ended("larp ended (code " + code + ")." + (lastError.Length > 0 ? " " + lastError : "") + " Log: " + Path.GetFileName(logPath));
                return;
            }
            if (window == IntPtr.Zero)
            {
                game.Refresh();
                if (game.MainWindowHandle == IntPtr.Zero) return;
                window = game.MainWindowHandle;
                windowSeen = DateTime.Now;
                if (PortedRows.Minimizes(store, opts)) WindowState = FormWindowState.Minimized;
                return;
            }
            // As the owner's TV script did: 2 s after the window appears it is restored and moved onto the chosen
            // display, at that display's size. Borderless fullscreen is larp's own at its start (LARP_DISPLAY_MODE,
            // Settings.Environment_); the launcher no longer posts an Alt+Enter for it (#415: it missed a window that
            // came late or without the focus, and Alt+Enter is the player's toggle).
            double since = (DateTime.Now - windowSeen).TotalSeconds;
            if (placed == 0 && since >= 2)
            {
                placed = 1;
                Screen target = null;
                foreach (Screen s in Screen.AllScreens) if (s.DeviceName == Settings.Value(store, opts, "display")) target = s;
                if (target != null && Screen.FromHandle(window).DeviceName != target.DeviceName)
                {
                    Native.ShowWindow(window, 9);   // SW_RESTORE
                    Rectangle b = target.Bounds;
                    Native.SetWindowPos(window, IntPtr.Zero, b.X, b.Y, b.Width, b.Height, 0x0040);   // SWP_SHOWWINDOW
                }
            }
        }

        // ---- a few things more than one tab uses ----

        void OpenLogs()
        {
            try { Process.Start("explorer.exe", "\"" + Settings.LogFolder(Store.LogDir) + "\""); }
            catch (Exception e) { Say("The logs folder could not be opened: " + e.Message, true); }
        }

        void SaveBugReport()
        {
            try
            {
                SaveStore();
                string zip = BugReport.Save(store, Settings.LarpExe());
                Say("Bug report saved: " + zip);
                Process.Start("explorer.exe", "/select,\"" + zip + "\"");
            }
            catch (Exception e) { Say("The bug report could not be made: " + e.Message, true); }
        }
    }
}
