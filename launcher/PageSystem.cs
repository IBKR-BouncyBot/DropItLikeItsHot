// The System tab (1.4): "All good" or "N to fix", the checks with their tags and one-click fixes (SystemChecks.cs),
// Check this PC for the causes of slow or crashing games, and this PC as a grid of names and values.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    // The System tab's head line: the summary at the left, its buttons at the right.
    class HeadLine : Panel, IFlow
    {
        readonly Label left;
        readonly ButtonRow right;

        public HeadLine(Label left, ButtonRow right)
        {
            BackColor = Color.Transparent;
            this.left = left; this.right = right;
            Controls.Add(left); Controls.Add(right);
        }

        public int Flow(int width)
        {
            int natural = 0;
            foreach (Control c in right.Controls) { Button b = c as Button; if (b != null && right.Showing(b)) natural += ButtonRow.Natural(b) + Theme.S(8); }
            int rw = Math.Min(width * 2 / 3, Math.Max(Theme.S(120), natural));
            int rh = Flows.Place(right, width - rw, 0, rw);
            left.MaximumSize = new Size(Math.Max(Theme.S(60), width - rw - Theme.S(12)), 0);
            int h = Math.Max(rh, left.PreferredSize.Height);
            left.Location = new Point(0, Math.Max(0, (Math.Min(h, Flows.ButtonH) - left.PreferredSize.Height) / 2));
            Size = new Size(width, h);
            return h;
        }
    }

    // A name and its value in the System tab's grid of this PC.
    class GridLine : Panel, IFlow
    {
        public readonly Label Name_, Value;

        public GridLine(string name)
        {
            BackColor = Color.Transparent;
            Name_ = Theme.Label(name, Theme.Small, Theme.Dim);
            Value = Theme.Label("", Theme.Small, Theme.Text);
            Controls.Add(Name_); Controls.Add(Value);
        }

        public int Flow(int width)
        {
            int col = Math.Min(width / 3, (int)(Theme.S(120) * Math.Max(1f, Scaling.Text * 0.9f)));
            Value.MaximumSize = new Size(Math.Max(Theme.S(60), width - col), 0);
            Name_.Location = new Point(0, 0);
            Value.Location = new Point(col, 0);
            Size = new Size(width, Math.Max(Name_.PreferredSize.Height, Value.PreferredSize.Height));
            return Height;
        }
    }

    // A check of the System tab: its dot, its name and tag (OK, Warning, Problem, Not known), what was found and why
    // under it, and its fix's button at the right.
    class CheckLine : Panel, IFlow
    {
        readonly Label name, tag, value;
        readonly Button fix;
        readonly Color colour;

        public CheckLine(SystemChecks.Check c, Button fix)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Color.Transparent;
            colour = c.Level == SystemChecks.Ok ? Theme.Good : c.Level == SystemChecks.Warning ? Theme.Warn : c.Level == SystemChecks.Problem ? Theme.Bad : Theme.Faint;
            name = Theme.Label(c.Name, Theme.Strong, Theme.Text);
            tag = Theme.Label(c.Level, Theme.Figures, colour == Theme.Faint ? Theme.Dim : colour);
            tag.BackColor = Theme.HighContrast ? Theme.Surface : Theme.Mix(Theme.Surface, Theme.Lift, 0.06);
            tag.Padding = new Padding(Theme.S(6), Theme.S(2), Theme.S(6), Theme.S(2));
            value = Theme.Label(c.Value + (c.Why != null ? " " + c.Why : ""), Theme.Small, Theme.Dim);
            this.fix = fix;
            Controls.AddRange(new Control[] { name, tag, value });
            if (fix != null) Controls.Add(fix);
        }

        public int Flow(int width)
        {
            int x = Theme.S(22), bw = fix == null ? 0 : Math.Max(Theme.S(160), ButtonRow.Natural(fix)), gap = Theme.S(16);
            int textW = Math.Max(Theme.S(80), width - x - (bw > 0 ? bw + gap : 0));
            name.Location = new Point(x, 0);
            tag.Location = new Point(x + name.PreferredWidth + Theme.S(10), Math.Max(0, (name.PreferredHeight - tag.PreferredHeight) / 2));
            value.MaximumSize = new Size(textW, 0);
            value.Location = new Point(x, name.PreferredHeight + Theme.S(4));
            int h = value.Top + value.PreferredSize.Height;
            if (fix != null) fix.SetBounds(width - bw, Math.Max(0, (h - Flows.ButtonH) / 2), bw, Flows.ButtonH);
            Size = new Size(width, Math.Max(h, fix == null ? 0 : Flows.ButtonH));
            Invalidate();
            return Height;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            int r = Math.Max(2, Theme.S(3));
            System.Drawing.Drawing2D.SmoothingMode was = e.Graphics.SmoothingMode;
            e.Graphics.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            using (SolidBrush b = new SolidBrush(colour)) e.Graphics.FillEllipse(b, Theme.S(2), name.Top + name.PreferredHeight / 2 - r, 2 * r, 2 * r);
            e.Graphics.SmoothingMode = was;
        }
    }

    partial class MainForm
    {
        // The last checks read (null: not yet), whether Check this PC's were among them, and whether a read runs.
        List<SystemChecks.Check> checks;
        List<SystemChecks.Check> shownChecks;
        SystemChecks.Facts lastFacts;
        bool checksFull, checking;
        int reads;   // which ReadChecks is the latest (a part of an older one is not shown)

        partial void PageSystem()
        {
            shownChecks = null;
            Label summary = Theme.Label("Checking…", Theme.Strong, Theme.Text);
            Button again = Do("Check again", delegate { ReadChecks(true); },
                "Reads the checks again: the driver, the game's files, the replacement shaders, GPU scheduling, the graphics larp runs on, RAM, the page file, free space, overlays and controller remappers. Nothing is changed.");
            Button all = Do("Apply all recommended", ApplyAll, "Every fix below that changes a Windows setting, in one go, after one question (administrator rights asked once where Windows needs them).");
            ButtonRow top = Buttons(again, all);
            top.Same = false;
            top.Min = 120;
            Label nothing = Theme.Label("Nothing changes until you press a button.", Theme.Small, Theme.Dim);
            GridLine cardLine = new GridLine("Graphics card"), driverLine = new GridLine("Driver"), memoryLine = new GridLine("Memory"), freeLine = new GridLine("Free space");
            CardStack head = new CardStack();
            head.Gap = 8;
            head.Add(new HeadLine(summary, top), nothing, cardLine, driverLine, memoryLine, freeLine);
            CardStack list = new CardStack();
            list.Gap = 14;
            AddTab("System", "What on this PC can make the game slow or crash, and what to do about it.", false,
                delegate
                {
                    if (checks == null) return "";
                    int n = checks.FindAll(c => c.Level == SystemChecks.Warning || c.Level == SystemChecks.Problem).Count;
                    return n > 0 ? n + " to fix" : checks.Exists(c => c.Pending) ? "…" : "OK";
                },
                delegate { if (checks == null && !checking) ReadChecks(true); else Rejudge(); },
                head, list);

            refreshers.Add(delegate
            {
                again.Enabled = !checking;
                all.Enabled = !checking && !busy && checks != null;   // nothing to apply until the results are in
                if (checks == null) { summary.Text = checking ? "Checking…" : ""; return; }
                string sum = SystemChecks.Summary(checks);
                summary.Text = sum;
                summary.ForeColor = sum == "All good" ? Theme.Good : sum == "checking…" ? Theme.Dim : Theme.Warn;
                top.Show(all, checks.Exists(c => c.Fix == SystemChecks.FixHags || c.Fix == SystemChecks.FixGpu || c.Fix == SystemChecks.FixPageFile));
                if (lastFacts != null)
                {
                    cardLine.Value.Text = lastFacts.Card == null ? "none found" : string.Format("{0}, {1:0} GB", lastFacts.Card, lastFacts.CardGb);
                    driverLine.Value.Text = lastFacts.Driver == null ? "not known" : SystemChecks.DriverName(lastFacts.Card, lastFacts.Driver);
                    memoryLine.Value.Text = string.Format("{0:0} GB RAM + {1:0} GB page file", Math.Ceiling(lastFacts.RamGb), Math.Max(0, lastFacts.CommitGb - lastFacts.RamGb));
                    List<string> free = new List<string>();
                    foreach (KeyValuePair<string, double> d in lastFacts.Free) free.Add(string.Format("{0}\\ {1:0} GB", d.Key, d.Value));
                    freeLine.Value.Text = free.Count == 0 ? "not known" : string.Join(", ", free.ToArray());
                }
                if (shownChecks == checks) return;
                shownChecks = checks;
                list.SuspendLayout();
                List<Control> old = new List<Control>();
                foreach (Control c in list.Controls) old.Add(c);
                list.Controls.Clear();
                foreach (Control c in old) c.Dispose();
                foreach (SystemChecks.Check c in checks)
                {
                    SystemChecks.Check check = c;
                    Button fix = c.Fix == null ? null : Do(c.FixName ?? FixName(c.Fix), delegate { RunFix(check); }, c.Why ?? "");
                    list.Add(new CheckLine(c, fix));
                }
                list.ResumeLayout();
            });
        }

        // Apply all recommended: the fixes that change a Windows setting (GPU scheduling, the graphics for larp, the page
        // file), after one question; administrator rights asked once for those that need them.
        void ApplyAll()
        {
            if (checks == null) return;
            string larp = Settings.LarpExe();
            List<SystemChecks.Check> todo = checks.FindAll(c => c.Fix == SystemChecks.FixHags || c.Fix == SystemChecks.FixGpu || c.Fix == SystemChecks.FixPageFile);
            if (todo.Count == 0) { Say("Nothing to apply: every Windows setting is as recommended."); return; }
            List<string> what = new List<string>();
            bool admin = false;
            foreach (SystemChecks.Check c in todo)
            {
                what.Add(c.Fix == SystemChecks.FixHags ? "Hardware-accelerated GPU scheduling → On" : c.Fix == SystemChecks.FixGpu ? "Windows graphics preference for larp.exe and larp-avx2.exe → High performance" : "Page file size → Managed by Windows");
                admin |= c.Fix != SystemChecks.FixGpu;
            }
            if (!Ask.Show(this, new Question
                {
                    Title = "Apply all recommended", Does = "Makes these " + todo.Count + " change" + (todo.Count == 1 ? "" : "s") + " to Windows settings.",
                    Why = "Each is a check on this tab that can make the game slow or crash.", Changes = string.Join("\n", what.ToArray()),
                    Admin = admin, Restart = admin, Undo = "each in Windows Settings, as on its own row",
                    Go = "Apply " + todo.Count + " change" + (todo.Count == 1 ? "" : "s"), Stay = "Cancel"
                })) return;
            List<string> done = new List<string>();
            if (todo.Exists(c => c.Fix == SystemChecks.FixGpu) && larp != null)
            {
                try { SystemChecks.UseCard(larp); done.Add("graphics for larp"); }
                catch (Exception e) { Say("Windows' graphics setting could not be written: " + e.Message, true); }
            }
            List<string> elevated = new List<string>();
            foreach (SystemChecks.Check c in todo) if (c.Fix != SystemChecks.FixGpu) elevated.Add(c.Fix);
            if (elevated.Count > 0)
            {
                int code = RunElevated(string.Join(",", elevated.ToArray()));
                if (code == 0) done.Add(elevated.Count == 2 ? "GPU scheduling and the page file (restart Windows for them)" : (elevated[0] == SystemChecks.FixHags ? "GPU scheduling" : "the page file") + " (restart Windows for it)");
                else Say("Not changed: administrator rights not given, or Windows refused.", true);
            }
            if (done.Count > 0) Say("Done: " + string.Join("; ", done.ToArray()) + ".");
            ReadChecks(true);
        }

        static string FixName(string fix)
        {
            return fix == SystemChecks.FixGame ? "Pick the game…" : fix == SystemChecks.FixClean ? "Clean old cache" : "Fix…";
        }

        // `larp windows-dev-mode` as administrator (Windows asks), off this thread; then the checks again.
        void TurnOnWinDevMode(string larp)
        {
            Busy(true);
            Say("Turning on Windows Developer Mode…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                int code = -1;
                string refused = null;
                try
                {
                    ProcessStartInfo i = new ProcessStartInfo(larp, "windows-dev-mode");
                    i.UseShellExecute = true; i.CreateNoWindow = true; i.WindowStyle = ProcessWindowStyle.Hidden;
                    i.WorkingDirectory = Path.GetDirectoryName(larp);
                    code = AdminRun.Start(i, 60000, out refused);   // only the program this version came with
                }
                catch (Exception ex) { Store.Warn("larp windows-dev-mode was not started (the rights refused, or it failed)", ex); }   // Win32Exception 1223: the rights were refused; any other: not started
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        Busy(false);
                        if (refused != null) Ask.Tell(this, "Windows Developer Mode", refused + "\n\nUnpack this version's package again into its folder (your data\\ and cache\\ stay), then try again.");
                        bool on = WinDevMode.On() == true;
                        Say(WinDevMode.Said(on ? 0 : code), !on);
                        ReadChecks(true);
                    });
                }
                catch (InvalidOperationException) { }   // the window closed meanwhile
            });
        }

        // This launcher again as administrator with --fix <names> (Windows asks); its exit code (-1: not run).
        int RunElevated(string fixes)
        {
            int code = -1;
            try
            {
                ProcessStartInfo i = new ProcessStartInfo(Application.ExecutablePath, "--fix " + fixes);
                i.WindowStyle = ProcessWindowStyle.Hidden;
                // Only the launcher's file as it started (AdminRun).
                string refused;
                code = AdminRun.Start(i, 30000, out refused);
                if (code == -2) code = -1;
                if (refused != null) Ask.Tell(this, "System", refused + "\n\nStart dilih-stable again, then try again.");
            }
            catch (Exception ex) { Store.Warn("the launcher's --fix was not started (the rights refused, or it failed)", ex); }   // the rights were refused
            return code;
        }

        // The checks judged again from what was read, with the settings as they are now (Texture detail changed on
        // Settings since): no read of this PC.
        void Rejudge()
        {
            if (checking || lastFacts == null || checks == null) return;
            string now = store.Get("textures", "full");
            if (now == lastFacts.Textures) return;
            lastFacts.Textures = now;
            checks = SystemChecks.Judge(lastFacts);
            shownChecks = null;
            Fill();
        }

        // The checks read off the window's thread, then shown.
        void ReadChecks(bool full)
        {
            if (checking) return;
            checking = true;
            Fill();
            string larp = Settings.LarpExe(), cache = larp == null ? null : Settings.Environment_(store, opts, larp)["LARP_CACHE_DIR"];
            int read = ++reads;
            // Each part shown as it comes in (SystemChecks.Read: the parts read at once, each at most 8 seconds).
            Action<SystemChecks.Facts> arrived = delegate(SystemChecks.Facts part)
            {
                Ui.Post(delegate
                {
                    if (read != reads || !checking) return;
                    checks = SystemChecks.Judge(part); checksFull = full; lastFacts = part;
                    Fill();
                });
            };
            ThreadPool.QueueUserWorkItem(delegate
            {
                List<SystemChecks.Check> got = null;
                SystemChecks.Facts facts = null;
                try { facts = SystemChecks.Read(store, larp, cache, full, arrived); got = SystemChecks.Judge(facts); }
                catch (Exception ex) { Store.Warn("the System checks could not be read", ex); }
                // Kept until the window has a handle: the start's read can be back before it (it was dropped, 1.4 test).
                Ui.Post(delegate
                {
                    if (read != reads) return;   // a newer read is out
                    checking = false;
                    if (got != null) { checks = got; checksFull = full; lastFacts = facts; }
                    Fill();
                });
            });
        }

        // A check's fix: what it changes, asked first; then the checks again.
        void RunFix(SystemChecks.Check c)
        {
            string larp = Settings.LarpExe();
            switch (c.Fix)
            {
                case SystemChecks.FixGame: PickGame(); ReadChecks(checksFull); return;
                case SystemChecks.FixHeap: ShaderHeap(); return;
                case SystemChecks.FixWinDev:
                    if (larp == null) return;
                    if (!Ask.Show(this, new Question { Title = "Windows Developer Mode", Does = "Turns on Windows Developer Mode, so larp can switch off the graphics driver's background shader compiling.",
                        Why = "Without it the driver keeps re-compiling shaders in the background for minutes while you play.",
                        Changes = "Windows Developer Mode → On", Admin = true, Undo = "Windows Settings > System > For developers > Developer Mode off",
                        Details = @"HKEY_LOCAL_MACHINE\" + WinDevMode.Key + "\n" + WinDevMode.Value + " = 1 (larp windows-dev-mode)", Go = "Turn on", Stay = "Cancel" })) return;
                    TurnOnWinDevMode(larp);
                    return;
                case SystemChecks.FixClean: ShowTab("Settings"); ShowSettings("Folders"); return;
                case SystemChecks.FixTextures:
                {
                    // Only shows the row and its help: the player picks the value.
                    ShowTab("Settings"); ShowSettings("Graphics");
                    Opt t = Array.Find(opts, x => x.Key == "textures");
                    if (t != null) help.Row(t, store);
                    Relayout();
                    return;
                }
                case SystemChecks.FixGpu:
                    if (larp == null) return;
                    if (!Ask.Show(this, new Question { Title = "Graphics for larp", Does = "Windows runs larp.exe and larp-avx2.exe (Play starts either) on your graphics card, not the graphics built into the processor.",
                        Why = "On a PC with two graphics, Windows may pick the slower one for the game.", Changes = "Windows graphics preference for larp.exe and larp-avx2.exe → High performance",
                        Undo = "Settings > System > Display > Graphics", Go = "Set high performance", Stay = "Cancel",
                        Details = @"HKEY_CURRENT_USER\Software\Microsoft\DirectX\UserGpuPreferences" + "\n" + string.Join(" = GpuPreference=2;\n", CpuLevel.Programs(larp).ToArray()) + " = GpuPreference=2;" })) return;
                    try { SystemChecks.UseCard(larp); Say("larp.exe and larp-avx2.exe run on the graphics card from their next start."); }
                    catch (Exception e) { Say("Windows' graphics setting could not be written: " + e.Message, true); }
                    ReadChecks(true);
                    return;
                case SystemChecks.FixMemory:
                    if (!Ask.Show(this, new Question { Title = "Card memory", Does = "Sets Texture detail to 2 levels down and Frame generation to Off, and adds SMALL_CARD_TRIM=1 to Further switches (larp's memory watch gives memory back earlier on a small card).",
                        Why = c.Why, Changes = "Those two settings (Settings > Picture and Frame generation) and one line of Further switches (Settings > Advanced), nothing else.",
                        Undo = "Set them again in Settings (or Reset page there) and take the line out of Further switches.", Go = "Use lighter settings", Stay = "Keep my settings" })) return;
                    store.Set("textures", "2 levels down");
                    store.Set("framegen", "off");
                    store.Set("extra", Switches.With(store.Get("extra", ""), "LARP_SMALL_CARD_TRIM", "1"));
                    SaveStore();
                    Push();
                    Fill();
                    Say("Texture detail 2 levels down and frame generation off, for the card's memory.");
                    return;
                case SystemChecks.FixHags:
                    Elevate(c, new Question { Title = "GPU scheduling", Does = "Turns on Windows' hardware-accelerated GPU scheduling.", Why = c.Why,
                        Changes = "One Windows setting (HwSchMode in the registry), as Settings > System > Display > Graphics > Default graphics settings does.",
                        Admin = true, Restart = true, Undo = "The same Windows setting, off.", Go = "Turn on", Stay = "Cancel" });
                    return;
                case SystemChecks.FixPageFile:
                    Elevate(c, new Question { Title = "Page file", Does = "Lets Windows manage the page file's size, which grows it when programs need more memory.", Why = c.Why,
                        Changes = "Windows' virtual memory setting: Automatically manage paging file size for all drives.",
                        Admin = true, Restart = true, Undo = "System Properties > Advanced > Performance Settings > Advanced > Virtual memory: your own size again.", Go = "Let Windows manage it", Stay = "Cancel" });
                    return;
            }
        }

        // A fix Windows allows administrators only: this launcher started again as administrator with --fix <name>
        // (Windows asks), after the player's yes.
        void Elevate(SystemChecks.Check c, Question q)
        {
            if (!Ask.Show(this, q)) return;
            int code = RunElevated(c.Fix);
            Say(code == 0 ? c.Name + ": done. Restart Windows for it to take effect." : c.Name + ": not changed (administrator rights not given, or Windows refused).", code != 0);
            ReadChecks(true);
        }
    }
}
