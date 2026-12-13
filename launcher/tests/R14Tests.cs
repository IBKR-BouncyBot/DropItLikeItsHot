// The r14 launcher changes (1.4, owner 12-12): one Check for updates button, keyboard shortcuts, save slots copied from
// another folder, screen-reader names.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;
using System.Windows.Forms;

namespace Larp
{
    static partial class LauncherTests
    {
        static void R14Tests(Opt[] opts, string repo)
        {
            UpdateButtonTests(repo);
            SaveCopyTests();
            ShortcutTests(repo);
            ScreenReaderTests(opts);
            SaveLabelTests();
            AutosaveTests(repo);
            VisePartsTests();
            AskTests();
            FixRoundTests();
            // Further switches: Enter is the box's (a new line), not Play's; Ctrl+Enter stays Play's (not in a field).
            using (SwitchBox box = new SwitchBox())
                Same("switches: Enter is a new line", SwitchBox.LinesBox.Takes(Keys.Enter) + " " + SwitchBox.LinesBox.Takes(Keys.Control | Keys.Enter) + " " + (box.Box is SwitchBox.LinesBox)
                    + " " + (Shortcuts.For(Keys.Control | Keys.Enter, 6, true) ?? "none"), "True False True none");
            // Background results for the window (UiQueue): ones that arrive before the window has a handle wait and run
            // once it has one (the start's System checks were dropped, 1.4 test); later ones run at once; none after it closed.
            using (Form w = new Form())
            {
                string ran = "";
                UiQueue q = new UiQueue(w);
                System.Threading.Thread early = new System.Threading.Thread(delegate() { q.Post(delegate { ran += "early "; }); });
                early.Start(); early.Join();
                string before = ran + q.Waiting;
                IntPtr made = w.Handle;   // the handle, as the window being shown makes it
                q.Flush();
                Application.DoEvents();
                string flushed = ran.Trim();
                System.Threading.Thread late = new System.Threading.Thread(delegate() { q.Post(delegate { ran += "late"; }); });
                late.Start(); late.Join();
                Application.DoEvents();
                Same("ui queue: before the handle, then after", before + " | " + flushed + " | " + ran + " " + q.Waiting, "1 | early | early late 0");
                w.Dispose();
                q.Post(delegate { ran += " closed"; });
                Application.DoEvents();
                Same("ui queue: none after the window closed", ran, "early late");
            }
            // The VISE page's row: the switch shows the part's state; the player's change is told, the page's own Set is not.
            ViseParts.Part part = new ViseParts.Part { Name = "vise-menu.asi", Rel = @"plugins\vise-menu.asi", Plugin = true, On = true };
            using (PartLine line = new PartLine(part))
            {
                string told = "";
                line.Flipped += delegate(PartLine l, bool on) { told += on ? "on " : "off "; };
                string first = line.Switch.Picked + " " + line.Switch.AccessibleName;
                line.Set(false);
                line.Switch.Picked = 0;
                Same("vise page: a row's switch", first + " | " + told.Trim() + " | " + line.Flow(600) + " > 0", "0 vise-menu.asi | on | " + line.Height + " > 0");
            }
        }

        // VISE's parts: listed from plugins\ and scripts\ and their .disabled\ folders (1.4.0's plugins\disabled\ too), VISE's
        // own told from the player's by VISE-files.txt; on and off by moving, never deleting; the script limit; the first
        // turn-on turns every plugin off.
        static void VisePartsTests()
        {
            string vise = Temp("viseparts");
            try
            {
                foreach (string f in new string[] { "vise_core.dll", @"plugins\vise-luau.asi", @"plugins\vise-menu.asi", @"plugins\vise-vfs.asi", @"plugins\disabled\vise-mnk.asi",
                    @"plugins\mine.asi", @"plugins\.disabled\other.asi", @"scripts\autosave.luau", @"scripts\trainer.luau", @"scripts\.disabled\old.luau",
                    @"scripts\examples\freecam.luau", @"scripts\lib\ui_kit.luau", @"scripts\notes.txt" })
                    Touch(Path.Combine(vise, f), f, 0);
                Touch(Path.Combine(vise, Addons.ViseRecord), "AA  vise_core.dll\r\nBB  plugins\\vise-luau.asi\r\nCC  plugins\\vise-menu.asi\r\nDD  plugins\\vise-vfs.asi\r\nEE  plugins\\disabled\\vise-mnk.asi\r\n", 0);
                Func<string> shown = () => string.Join(" ", ViseParts.List(vise).ConvertAll(x => (x.On ? "+" : "-") + x.Name + (x.Own ? "*" : "")).ToArray());
                Same("vise parts: listed", shown(), "+vise-luau.asi +vise-menu.asi -vise-mnk.asi +vise-vfs.asi +mine.asi* -other.asi* +autosave.luau -old.luau* +trainer.luau*");
                Same("vise parts: 1.4.0's disabled\\ moved into .disabled\\ once", string.Join(" ", ViseParts.Migrate(vise).ToArray()) + " " + Directory.Exists(Path.Combine(vise, @"plugins\disabled"))
                    + " " + File.Exists(Path.Combine(vise, @"plugins\.disabled\vise-mnk.asi")) + " " + ViseParts.Migrate(vise).Count, "vise-mnk.asi False True 0");
                Same("vise parts: what each is", ViseParts.Describe(ViseParts.List(vise).Find(x => x.Name == "vise-mnk.asi")).Contains("fights larp's") + " " + ViseParts.Describe(ViseParts.List(vise).Find(x => x.Name == "mine.asi")).Contains("your own"), "True True");
                // First turn-on: every plugin off (moved, not deleted); scripts as they were.
                Same("vise parts: the first turn-on", string.Join(" ", ViseParts.AllPluginsOff(vise).ToArray()) + " | " + shown(),
                    "vise-luau.asi vise-menu.asi vise-vfs.asi mine.asi | -vise-luau.asi -vise-menu.asi -vise-mnk.asi -vise-vfs.asi -mine.asi* -other.asi* +autosave.luau -old.luau* +trainer.luau*");
                ViseParts.Part luau = ViseParts.List(vise).Find(x => x.Name == "vise-luau.asi");
                Same("vise parts: a plugin back on", (ViseParts.Set(vise, luau, true) ?? "ok") + " " + File.Exists(Path.Combine(vise, @"plugins\vise-luau.asi")) + " " + File.Exists(Path.Combine(vise, @"plugins\.disabled\vise-luau.asi")), "ok True False");
                // The script limit (vise.ini [luau] max_scripts; 8 when not set): one more refused, as VISE's menu does.
                Same("vise parts: the script limit", ViseParts.MaxScripts(vise) + " " + ViseParts.MaxScripts(Path.Combine(vise, "none")), "8 8");
                Touch(Path.Combine(vise, "vise.ini"), "[vise]\nmax_scripts = 1\n[luau]\nmax_scripts = 2\n", 0);
                ViseParts.Part old = ViseParts.List(vise).Find(x => x.Name == "old.luau");
                Same("vise parts: over the limit refused", (ViseParts.Set(vise, old, true) ?? "ok").Contains("at most 2 scripts") + " " + File.Exists(Path.Combine(vise, @"scripts\.disabled\old.luau")), "True True");
                // Never over another file.
                Touch(Path.Combine(vise, @"scripts\.disabled\trainer.luau"), "another", 0);
                ViseParts.Part trainer = ViseParts.List(vise).Find(x => x.Name == "trainer.luau");
                Same("vise parts: never over another file", (ViseParts.Set(vise, trainer, false) ?? "ok").Contains("is there already") + " " + File.ReadAllText(Path.Combine(vise, @"scripts\trainer.luau")), "True scripts\\trainer.luau");
            }
            finally { try { Directory.Delete(vise, true); } catch (IOException) { } }
        }

        // The autosave script, opt-in: the package keeps it outside VISE's scripts\, Install copies it in, Remove takes it
        // on and off the VISE way (scripts\.disabled\), the card's text is read from the script, an update never puts it back.
        static void AutosaveTests(string repo)
        {
            // VISE is not in the package (owner 12-12): only our script, in bin\vise-scripts\, outside VISE's folder.
            string package = Path.Combine(repo, @"package\bin\vise-scripts");
            Same("autosave: the package's copy in vise-scripts\\, no VISE in the package", File.Exists(Path.Combine(package, "autosave.luau")) + " " + Directory.Exists(Path.Combine(repo, @"package\bin\vise")), "True False");
            Same("autosave: the card's text from the script", Autosave.About(Path.Combine(package, "autosave.luau")) ?? "none",
                "Saves the game by itself every 5 minutes of real time, the first 2 minutes after loading; when the game refuses (a menu, a mission moment) it tries again 20 seconds later. The saves go into your normal save slots (Saves tab). It runs only while VISE is on.");
            Same("autosave: times", Autosave.Time(60) + " / " + Autosave.Time(90) + " / " + Autosave.Time(600), "1 minute / 90 seconds / 10 minutes");
            string top = Temp("autosave"), larp = Path.Combine(top, @"bin\larp.exe");
            try
            {
                Touch(larp, "", 0);
                Touch(Autosave.Optional(larp), "local CFG = {\n    interval_s = 600,\n    first_delay_s = 60,\n}\n", 0);
                Same("autosave: not installed by default", Autosave.Present(larp) + " " + Autosave.About(Autosave.Optional(larp)).Contains("every 10 minutes"), "False True");
                Autosave.Install(larp);
                string vise = Path.Combine(top, @"bin\vise");
                Same("autosave: put in off, then turned on the VISE way", Autosave.Present(larp) + " " + Autosave.Installed(larp) + " " + File.Exists(Path.Combine(vise, @"scripts\.disabled\autosave.luau")), "True False True");
                ViseParts.Part p = ViseParts.List(vise).Find(x => x.Name == Autosave.Name);
                Same("autosave: on", (ViseParts.Set(vise, p, true) ?? "ok") + " " + Autosave.Installed(larp) + " " + p.Own, "ok True False");
                Same("autosave: off, not deleted", (ViseParts.Set(vise, p, false) ?? "ok") + " " + Autosave.Installed(larp) + " " + Autosave.Present(larp), "ok False True");
                File.Delete(Autosave.Optional(larp));
                Directory.Delete(Path.Combine(vise, "scripts"), true);
                string error = "none";
                try { Autosave.Install(larp); } catch (FileNotFoundException) { error = "missing"; }
                Same("autosave: no package copy, refused", error + " " + Autosave.Present(larp) + " " + (Autosave.About(Autosave.Optional(larp)) ?? "null"), "missing False null");
                Same("autosave: an update puts only the package's copy", (Updates.Keep(@"bin\vise-scripts\autosave.luau", false) || Updates.PlayersVise(@"bin\vise-scripts\autosave.luau", top)) ? "keep" : "put", "put");
            }
            finally { try { Directory.Delete(top, true); } catch (IOException) { } }
        }

        // Save labels (Saves tab): the label after binary bytes, at an even or an odd offset, never binary read as CJK
        // characters. Synthetic headers (made here, not from a save).
        static void SaveLabelTests()
        {
            Func<int, byte[], string, byte[]> header = (at, before, label) =>
            {
                byte[] h = new byte[296];
                Array.Copy(before, 0, h, 0, before.Length);
                byte[] text = System.Text.Encoding.Unicode.GetBytes(label);
                Array.Copy(text, 0, h, at, text.Length);
                return h;
            };
            // Binary that reads as four CJK characters at even offsets (U+6F11 U+5E22 U+4E33 U+7A44), then the label.
            byte[] binary = { 6, 0, 0, 0, 0x11, 0x6f, 0x22, 0x5e, 0x33, 0x4e, 0x44, 0x7a, 0, 0, 0, 0, 0x7f, 0x13, 9, 0, 0xf0, 0x40, 0x1c, 0 };
            Same("save label: after binary", Saves.HeaderLabel(header(36, binary, "Ride or Die")), "Ride or Die");
            Same("save label: an autosave", Saves.HeaderLabel(header(36, binary, "(Autosave) Company Property")), "(Autosave) Company Property");
            // At an odd offset: read at even offsets "Co" is U+6F43, which 1.4 showed.
            Same("save label: odd offset", Saves.HeaderLabel(header(37, binary, "Company Cars")), "Company Cars");
            Same("save label: binary only", Saves.HeaderLabel(header(0, binary, "")), "");
            Same("save label: Latin-1", Saves.HeaderLabel(header(36, binary, "Caf\u00e9 Racer")), "Caf\u00e9 Racer");
            Same("save label: not mostly ASCII", Saves.HeaderLabel(header(36, binary, "\u00e9\u00e8\u00e0\u00f9\u00e2")), "");
            Same("save label: shown as the slot", new Saves.Slot { Name = "SARC0004", Label = Saves.HeaderLabel(new byte[296]) }.Shown, "Slot 0004");
        }

        // Screen readers: every row's control named by its label and described by its help's first sentence; a painted
        // control says its value; the tabs say they are tabs.
        static void ScreenReaderTests(Opt[] opts)
        {
            Same("reader: first sentence", Speak.First("Does this. And more.\nOther line") + "|" + Speak.First("One line") + "|" + (Speak.First("") ?? "-"), "Does this.|One line|-");
            foreach (Group g in new Group[] { Group.Upscaling, Group.FrameGen, Group.Picture, Group.Game, Group.Advanced, Group.Controls, Group.Addons })
            {
                Opt[] rows = Settings.In(opts, g);
                OptionsPanel panel = new OptionsPanel(new Store(), new HelpPane(), 500, rows, delegate { });
                List<string> wrong = new List<string>();
                foreach (Control c in panel.Controls)
                {
                    if (!(c is IPick)) continue;
                    Opt row = Array.Find(rows, o => o.Label == c.AccessibleName);
                    if (row == null) { wrong.Add("unnamed " + c.GetType().Name); continue; }
                    if (c is Picker && Array.IndexOf(row.Names, c.AccessibilityObject.Value) < 0) wrong.Add(row.Key + " value " + c.AccessibilityObject.Value);
                    if (c is Picker && c.AccessibilityObject.Role != AccessibleRole.Slider) wrong.Add(row.Key + " role");
                }
                Same("reader: rows of " + g, string.Join(", ", wrong.ToArray()), "");
            }
            NavButton tab = new NavButton("Saves");
            tab.Meta = "Main";
            Same("reader: a tab", tab.AccessibleName + " " + tab.AccessibilityObject.Role + " " + tab.AccessibilityObject.Value, "Saves PageTab Main");
            UnderTabs strip = new UnderTabs("All", "Warnings");
            Same("reader: a strip", strip.AccessibilityObject.Role + " " + strip.AccessibilityObject.Value, "PageTabList All");
        }

        // A question's window, pressed as a player presses it (its button's click): Esc presses CancelButton.
        static int Pressed(AskForm f, IButtonControl b)
        {
            typeof(Control).GetMethod("OnClick", System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance).Invoke(b, new object[] { EventArgs.Empty });
            return f.Answer;
        }

        // Esc and closing a question: the Bring-over question's Esc is Not now (1.4 review: it was the last button, Don't
        // ask again); a Choose without a cancel index keeps the last; the data folder's is Not now (its last). The default
        // button has the focus, not Details.
        static void AskTests()
        {
            using (AskForm f = new AskForm(new Question { Does = "x", Go = CarryOver.FirstStartButtons[0], Cancel = CarryOver.FirstStartCancel }, CarryOver.FirstStartButtons))
            {
                string first = ((Button)f.AcceptButton).Text + " " + (f.ActiveControl == (Control)f.AcceptButton);
                Same("ask: Esc on Bring over", CarryOver.FirstStartButtons[Pressed(f, f.CancelButton)] + " | " + first, "Not now | Bring over\u2026 True");
            }
            using (AskForm f = new AskForm(new Question { Does = "x", Go = "A" }, new string[] { "A", "B", "C" }))
                Same("ask: Esc without a cancel index", Pressed(f, f.CancelButton).ToString(), "2");
            string[] buttons;
            Relocate.Text(new List<Relocate.Plan> { new Relocate.Plan { Name = "data", Old = @"C:\u", New = @"D:\i\data", Fits = true, Bytes = 10 } }, @"D:\i", out buttons);
            using (AskForm f = new AskForm(new Question { Does = "x", Go = buttons[0] }, buttons))
                Same("ask: Esc on the data folder's question", buttons[Pressed(f, f.CancelButton)], Relocate.NotNow);
            // The first start's update question: Esc and closing are No.
            using (AskForm f = new AskForm(new Question { Does = Updates.AskText, Go = "Yes", Cancel = 1 }, new string[] { "Yes", "No" }))
            {
                Store st = new Store();
                Updates.Answer(st, Pressed(f, f.CancelButton));
                Same("ask: Esc on the update question", st.Get(Updates.CheckKey, ""), "off");
            }
        }

        // The fix round's smaller items (1.4 review): versions never overflow, the System dot while checking, the CPU
        // build not waited for on the window's thread, the nvprofile/graphics texts, no game-run variable for VISE.
        static void FixRoundTests()
        {
            Same("versions: no overflow", string.Join(".", Updates.Parts("99999999999.1").ConvertAll(n => n.ToString()).ToArray()) + "|" + string.Join(".", Updates.Parts("1.2.3.4.5.6.7.8.9").ConvertAll(n => n.ToString()).ToArray())
                + "|" + Updates.Newer("99999999999999999999", "1.4") + "|" + Updates.Newer("1.4.1", "1.4"), "|1.2.3.4.5.6.7.8|False|True");
            List<SystemChecks.Check> pending = new List<SystemChecks.Check> { new SystemChecks.Check { Name = "a", Level = SystemChecks.Ok, Pending = true } };
            List<SystemChecks.Check> good = new List<SystemChecks.Check> { new SystemChecks.Check { Name = "a", Level = SystemChecks.Ok } };
            Same("system dot", (SystemChecks.Dot(null) == Theme.Faint) + " " + (SystemChecks.Dot(pending) == Theme.Dim) + " " + (SystemChecks.Dot(good) == Theme.Good), "True True True");
            Same("cpu build: not waited for", CpuLevel.Pick(@"C:\x\larp.exe", CpuLevel.NotYet, null, null, true, false).Why, "the processor check (larp cpu-level) was not done yet");
            // The VISE page's warning: the autosave on but VISE or its Luau plugin off.
            List<ViseParts.Part> parts = new List<ViseParts.Part> { new ViseParts.Part { Name = "autosave.luau", On = true }, new ViseParts.Part { Name = "vise-luau.asi", Plugin = true, On = false } };
            string idleOff = MainForm.AutosaveIdle(parts, false), idleLuau = MainForm.AutosaveIdle(parts, true);
            parts[1].On = true;
            string runs = MainForm.AutosaveIdle(parts, true) ?? "runs";
            parts[0].On = false; parts[1].On = false;
            Same("vise: the autosave's warning", idleOff.Contains("VISE is off") + " " + idleLuau.Contains("vise-luau.asi is off") + " " + runs + " " + (MainForm.AutosaveIdle(parts, false) ?? "none"), "True True runs none");
            System.Diagnostics.ProcessStartInfo i = new System.Diagnostics.ProcessStartInfo("x.exe") { UseShellExecute = false };
            AdminRun.NoVise(i);
            Same("vise: not started in larp's helper runs", i.EnvironmentVariables["VISE_DISABLE_BOOTSTRAP"], "1");
            // The administrator start's check: the list read, a file of other contents refused, one of the same started.
            Dictionary<string, string> list = AdminRun.Parse("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  larp.exe\nnot a line\n");
            string dir = Temp("admin"), exe = Path.Combine(dir, "larp.exe");
            try
            {
                File.WriteAllText(exe, "");
                string refused;
                using (FileStream held = AdminRun.Hold(exe, list["LARP.EXE"], out refused))
                {
                    // While held for the start, the file cannot be swapped.
                    string swapped = "no";
                    try { File.Move(exe, exe + ".old"); swapped = "yes"; } catch (IOException) { }
                    Same("admin: same file held", (held != null) + " " + (refused ?? "-") + " " + swapped, "True - no");
                }
                File.WriteAllText(exe, "planted");
                using (FileStream held = AdminRun.Hold(exe, list["larp.exe"], out refused))
                    Same("admin: other contents refused", (held == null) + " " + refused, "True larp.exe is not the file this version of dilih-stable came with (its SHA-256 differs), so it is not started with administrator rights.");
            }
            finally { Directory.Delete(dir, true); }
        }

        // Keyboard shortcuts: Ctrl+1..n the tabs, Ctrl+Enter Play (not in a text field), nothing else taken.
        static void ShortcutTests(string repo)
        {
            Func<Keys, bool, string> k = (keys, text) => Shortcuts.For(keys, 6, text) ?? "-";
            Same("keys: the tabs", k(Keys.Control | Keys.D1, false) + "|" + k(Keys.Control | Keys.D6, false) + "|" + k(Keys.Control | Keys.NumPad2, false) + "|" + k(Keys.Control | Keys.D7, false) + "|" + k(Keys.Control | Keys.D1, true),
                "tab 0|tab 5|tab 1|-|tab 0");
            Same("keys: play", k(Keys.Control | Keys.Enter, false) + "|" + k(Keys.Control | Keys.Enter, true) + "|" + k(Keys.Enter, false), "play|-|-");
            Same("keys: nothing else", k(Keys.D1, false) + "|" + k(Keys.Control | Keys.Shift | Keys.D1, false) + "|" + k(Keys.Alt | Keys.D1, false) + "|" + k(Keys.Escape, false) + "|" + k(Keys.Control | Keys.A, true),
                "-|-|-|-|-");
            string[] pages = { "Graphics", "Upscaling & Frame generation", "Controls" };
            Same("keys: Settings pages", k(Keys.Control | Keys.Tab, false) + "|" + k(Keys.Control | Keys.Shift | Keys.Tab, true) + "|" + k(Keys.Tab, false) + "|" + Shortcuts.Next(pages, "Controls", 1) + "|" + Shortcuts.Next(pages, "Graphics", -1),
                "page 1|page -1|-|Graphics|Controls");
            Same("keys: shown", Shortcuts.TabKey(0) + " " + Shortcuts.TabKey(5) + " " + Shortcuts.PlayKey, "Ctrl+1 Ctrl+6 Ctrl+Enter");
            // Esc: every dialog of the launcher has a Cancel or Close for it; the key editor closes on Esc only when no key is
            // being recorded (its own KeyDown), the carry-over's progress presses its Cancel.
            string keysCs = File.ReadAllText(Path.Combine(repo, @"launcher\KeyBindings.cs")), carry = File.ReadAllText(Path.Combine(repo, @"launcher\CarryOver.cs"));
            Same("keys: Esc", keysCs.Contains("if (recording == null) { if (e.KeyCode == Keys.Escape) { e.Handled = true; f.Close(); } return; }") + " " + carry.Contains("e.KeyCode == System.Windows.Forms.Keys.Escape && cancel.Enabled"), "True True");
        }

        // Check for updates: one button, the Play tab's version line; texts point there.
        static void UpdateButtonTests(string repo)
        {
            List<string> at = new List<string>();
            foreach (string f in Directory.GetFiles(Path.Combine(repo, "launcher"), "*.cs"))
                if (Regex.IsMatch(File.ReadAllText(f), "Do\\(\"Check for updates\"")) at.Add(Path.GetFileName(f));
            Same("updates: one Check for updates button", string.Join(" ", at.ToArray()), "PagePlay.cs");
            string ported = File.ReadAllText(Path.Combine(repo, @"launcher\PortedRows.cs"));
            Same("updates: no text points at Game & Folders' button", ported.Contains("Check for updates on Game & Folders").ToString(), "False");
        }

        // Copy from another folder (Saves tab): the other folder's saves found, the slots picked copied into free slots here
        // (never over one), a backup first, the other folder only read.
        static void SaveCopyTests()
        {
            string root = Temp("savecopy"), mine = Path.Combine(root, @"data\7952987A\saves"), old = Path.Combine(root, "old"), theirs = Path.Combine(old, @"data\7952987A\saves");
            string backups = Path.Combine(root, "backups");
            try
            {
                MakeSave(mine, "Player", "Player", "my profile", 5);
                MakeSave(mine, "SARC0000", "Mine", "a", 3);
                MakeSave(theirs, "Player", "Player", "their profile", 5);
                MakeSave(theirs, "SARC0000", "Theirs", "x", 2);
                MakeSave(theirs, "SARC0015", "(Autosave) Theirs too", "y", 1);
                Directory.CreateDirectory(Path.Combine(root, "empty"));
                Same("copy slots: found", (Saves.FindIn(old) == theirs) + " " + (Saves.FindIn(Path.Combine(old, "data")) == theirs) + " " + (Saves.FindIn(theirs) == theirs)
                    + " " + (Saves.FindIn(Path.Combine(root, "empty")) == null) + " " + (Saves.FindIn(Path.Combine(root, "nowhere")) == null), "True True True True True");
                Same("copy slots: the same folder", Saves.SameFolder(mine, mine + "\\") + " " + Saves.SameFolder(mine, theirs), "True False");
                Same("copy slots: free here", string.Join(",", Saves.FreeSlots(Saves.HomeConfig(mine)).GetRange(0, 2).ToArray()) + " " + Saves.FreeSlots(Saves.HomeConfig(mine)).Count, "SARC0001,SARC0002 14");

                List<Saves.Slot> picked = Saves.List(theirs).FindAll(s => s.IsSlot);
                string before = Snapshot(theirs), mineBefore = Snapshot(mine);
                DateTime now = new DateTime(2026, 12, 12, 10, 0, 0);
                // Refused before anything changes: more slots than are free, a slot of these saves, none.
                List<Saves.Slot> many = new List<Saves.Slot>();
                for (int i = 0; i < 15; i++) many.Add(picked[0]);
                string refused = "";
                foreach (List<Saves.Slot> bad in new List<Saves.Slot>[] { many, Saves.List(mine).FindAll(s => s.IsSlot), new List<Saves.Slot>() })
                    try { Saves.CopyIn(mine, bad, backups, now); refused += "copied "; } catch (InvalidOperationException) { refused += "refused "; }
                Same("copy slots: refused", refused + (Snapshot(mine) == mineBefore) + " " + Directory.Exists(backups), "refused refused refused True False");

                List<string> said = Saves.CopyIn(mine, picked, backups, now);
                Same("copy slots: into free slots, newest first", string.Join(" | ", said.ToArray()), "(Autosave) Theirs too \u2192 slot 0001 | Theirs \u2192 slot 0002");
                List<Saves.Slot> now_ = Saves.List(mine);
                Func<string, string> data = n => { Saves.Slot s = now_.Find(x => x.Name == n); return s == null ? "-" : s.Shown + "=" + File.ReadAllText(Path.Combine(s.Version, "0")); };
                Same("copy slots: the saves here", data("SARC0000") + " " + data("SARC0001") + " " + data("SARC0002") + " " + data("Player") + " " + data("SARC0015"),
                    "Mine=a (Autosave) Theirs too=y Theirs=x Player=my profile -");
                Same("copy slots: a backup first, the other folder unchanged", Saves.Backups(backups).Exists(b => b.Why == "before copy in") + " " + (Snapshot(theirs) == before), "True True");
            }
            finally { Directory.Delete(root, true); }
        }
    }
}
