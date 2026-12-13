// The launcher's look and its settings file, taken over from DILIH's launcher (DropItLikeItsHot,
// launcher\Launcher.cs: the theme, the custom-drawn controls, the options rows and launcher.ini) with
// only the names of DILIH and its switches taken out. Launcher.cs is what is larp's.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

namespace Larp
{
    // launcher.ini (%LOCALAPPDATA%\dilih-stable\launcher since 1.4, %LOCALAPPDATA%\larp-launcher before; LARP_LAUNCHER_DIR puts
    // it elsewhere, for tests): key=value lines; in a value a line break is written as \n, a backslash as two.
    class Store
    {
        public static readonly string Dir = Environment.GetEnvironmentVariable("LARP_LAUNCHER_DIR") ?? Home();
        public static readonly string LogDir = Path.Combine(Dir, "logs");
        readonly Dictionary<string, string> values = new Dictionary<string, string>();
        // The keys this launcher set since it last read or wrote the file, and the file's time then. When another
        // program wrote the file meanwhile (another copy of the launcher),
        // Save reads it again and puts only these keys over it, so what the other program wrote stays (before,
        // the launcher's copy, read at its start, replaced it when the window closed).
        readonly Dictionary<string, bool> changed = new Dictionary<string, bool>();
        DateTime written = DateTime.MinValue;
        static string File_ { get { return Path.Combine(Dir, "launcher.ini"); } }

        // A line in the launcher's own log (logs\launcher.log: what it did by itself, as the saves copied into the user
        // folder); the bug report takes it.
        public static void Note(string line)
        {
            try
            {
                Directory.CreateDirectory(LogDir);
                File.AppendAllText(Path.Combine(LogDir, "launcher.log"), DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + "  " + line + "\r\n", Encoding.UTF8);
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }

        // Something that went wrong but was gone past (1.4 review: no exception swallowed without a word): one WARN line.
        public static void Warn(string line) { Note("WARN " + line); }

        // `e` gone past while doing `what`: one WARN line with its type and message.
        public static void Warn(string what, Exception e) { Warn(what + ": " + e.GetType().Name + ": " + e.Message); }

        // The launcher's folder (1.4, the rename to dilih-stable): %LOCALAPPDATA%\dilih-stable\launcher, with the older
        // launcher's launcher.ini and backups\ copied in once from %LOCALAPPDATA%\larp-launcher (CarryFrom).
        static string Home()
        {
            string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            string dir = Path.Combine(Path.Combine(local, "dilih-stable"), "launcher");
            try { CarryFrom(Path.Combine(local, "larp-launcher"), dir); }
            catch (Exception) { }   // the older folder stays as it is; this launcher starts with its own defaults
            return dir;
        }

        // Once, when `dir` has no launcher.ini and `old` has one: launcher.ini and backups\ (the save backups) copied from
        // `old` into `dir`, each file checked (size and SHA-256) before it counts; launcher.ini last, so a copy cut short
        // is done again at the next start. Logs are not copied. Nothing in `old` is changed or deleted (an older launcher
        // still uses it). True: copied now.
        public static bool CarryFrom(string old, string dir)
        {
            string ini = Path.Combine(dir, "launcher.ini"), oldIni = Path.Combine(old, "launcher.ini");
            if (File.Exists(ini) || !File.Exists(oldIni)) return false;
            Directory.CreateDirectory(dir);
            string backups = Path.Combine(old, "backups");
            if (Directory.Exists(backups))
                foreach (string f in Directory.GetFiles(backups, "*", SearchOption.AllDirectories))
                {
                    string to = Path.Combine(Path.Combine(dir, "backups"), f.Substring(backups.Length).TrimStart('\\'));
                    if (!File.Exists(to)) Seed.CopyChecked(f, to);
                }
            Seed.CopyChecked(oldIni, ini);
            return true;
        }

        public static Store Load()
        {
            Store s = new Store();
            s.written = WriteTime();
            Read(s.values);
            return s;
        }

        // The file's last write (MinValue: no file).
        static DateTime WriteTime()
        {
            try { return File.Exists(File_) ? File.GetLastWriteTimeUtc(File_) : DateTime.MinValue; }
            catch (Exception) { return DateTime.MinValue; }
        }

        // The file's keys into `into`; false when it could not be read.
        static bool Read(Dictionary<string, string> into)
        {
            try
            {
                foreach (string line in File.ReadAllLines(File_, Encoding.UTF8))
                {
                    int eq = line.IndexOf('=');
                    if (eq > 0) into[line.Substring(0, eq)] = Unescape(line.Substring(eq + 1));
                }
                return true;
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return false;
        }

        // \\ is a backslash, \n a line break (a path may hold "\n" itself).
        static string Unescape(string v)
        {
            StringBuilder b = new StringBuilder(v.Length);
            for (int i = 0; i < v.Length; i++)
            {
                if (v[i] == '\\' && i + 1 < v.Length) { i++; b.Append(v[i] == 'n' ? '\n' : v[i]); }
                else b.Append(v[i]);
            }
            return b.ToString();
        }

        public string Get(string key, string otherwise)
        {
            string v;
            return values.TryGetValue(key, out v) ? v : otherwise;
        }

        public bool Has(string key) { return values.ContainsKey(key); }

        public void Set(string key, string value)
        {
            value = value ?? "";
            string was;
            if (values.TryGetValue(key, out was) && was == value) return;
            values[key] = value;
            changed[key] = true;
        }

        // Why the last Save failed (null: it did not): the window says so instead of losing the change quietly.
        public string Error;

        public bool Save()
        {
            Error = null;
            try
            {
                Directory.CreateDirectory(Dir);
                Dictionary<string, string> disk = new Dictionary<string, string>();
                DateTime now = WriteTime();
                if (now != written && now != DateTime.MinValue && Read(disk))
                {
                    foreach (string key in changed.Keys) disk[key] = values[key];
                    values.Clear();
                    foreach (KeyValuePair<string, string> p in disk) values[p.Key] = p.Value;
                }
                List<string> lines = new List<string>();
                foreach (KeyValuePair<string, string> p in values) lines.Add(p.Key + "=" + p.Value.Replace("\r", "").Replace("\\", "\\\\").Replace("\n", "\\n"));
                lines.Sort(StringComparer.Ordinal);
                File.WriteAllLines(File_, lines.ToArray(), new UTF8Encoding(false));
                written = WriteTime();
                changed.Clear();
                return true;
            }
            catch (IOException e) { Error = e.Message; }
            catch (UnauthorizedAccessException e) { Error = e.Message; }
            return false;
        }
    }

    // Where a row is shown: the page of the window's sidebar it is on.
    enum Group { Game, Display, Upscaling, FrameGen, Picture, Controls, Keyboard, Advanced, Addons }

    // A row's control: a drop-down list, the values side by side, or a slider over them.
    enum Kind { List, Segments, Slider }

    // One row: a setting and the values it offers. Ini or Env says where larp reads it; a row with
    // neither is used by the launcher itself (console, window, display, priority, precompile).
    class Opt
    {
        public Group Group;
        public string Key, Label, Otherwise, Hint;
        public string[] Values, Names;
        public string Ini;      // its key in the game's settings.ini, which the F10 menu also changes (null: not there)
        public string[] Inis;   // or several keys of settings.ini that the row sets together (null: not such a row)
        public string[][] Presets;   // with Inis: the keys' texts for each of Values (a null entry: the keys are left alone)
        public string Env;      // the variable larp reads it from (null: none)
        public string[] Sets;   // the variable's text for each of Values (null: the value itself; a null entry: not set)
        public string Disabled; // why the row is greyed out and not used (null: it is not)
        public string Held;     // the one value a player's run offers and runs at, the others held back until DEV=1 is in Further switches (null: every value)
        public string HeldWhy;  // with Held: why, the greyed-out row's tooltip
        public Kind Kind;
        public string[] Notes;  // a line about each value, shown in the open list (null, or a null entry: none)
        public string[] Tags;   // a word beside each value ("RTX 50"); a list also tags the default (null: none)
        public Func<Store, string[]> NamesFor;   // names that depend on another row's value (null: Names stay)
        public Func<string, bool> Takes;   // a value outside Values the row also keeps (resolution's own WxH; null: none)
        public Func<string, string> Custom;   // asks for such a value when "custom" is picked: the new one, or null (kept)
        public string[] PlayerValues;   // with some values locked in a player's run: the ones it takes (null: every value)
        public string Mode;     // the Controls page's mode it is shown in (Settings.ShownIn): "pad" for Controller only (null: either; Group.Keyboard's rows: Keyboard & Mouse only)
        // Why the row does nothing with the other rows as they are now (null: it does something). The row is greyed out
        // and its help starts with the reason; unlike Disabled its value is still given to the game. One rule for every
        // page (1.4): "rows that do nothing in the current combination are greyed out".
        public Func<Store, string> Idle;
        public Opt(Group group, string key, string label, string otherwise, string[] values, string[] names, string hint)
        {
            Group = group; Key = key; Label = label; Otherwise = otherwise; Values = values; Names = names; Hint = hint;
            Kind = values.Length == 2 ? Kind.Segments : Kind.List;
        }

        // The row's value: the stored one if the list has it, else the default; a held row's Held, unless DEV=1
        // is in Further switches. What the list shows and what a run gets both come from here.
        public string Of(Store s)
        {
            bool dev = Settings.Dev(s);
            if (Held != null && !dev) return Held;
            string v = s.Get(Key, Otherwise);
            return Has(v) && Offers(v, dev) ? v : Otherwise;
        }

        // Locked in a player's run, so a player cannot change it: held to one value (Held: the launcher's mirror of
        // what larp holds in a player's run; since the console defaults larp-game settings.rs holds no settings.ini
        // value back, which the launcher tests check) or a list of one value (Screen gradient, held On for #203).
        // Shown only in Developer mode (DEV=1), owner for 1.3: "if there is a locked setting dont advertise it unless
        // in dev mode".
        public bool Locked { get { return Held != null || Values.Length == 1; } }

        // Whether `v` is offered: every value in Developer mode, else those of PlayerValues (null: all).
        public bool Offers(string v, bool dev)
        {
            return dev || PlayerValues == null || Array.IndexOf(PlayerValues, v) >= 0 || (Takes != null && Takes(v));
        }

        // The row as it is shown: null when it is locked and Developer mode is off; with some values locked, a
        // copy offering only the others; else the row itself. No hint or greyed entry says what is left out.
        public Opt Shown(bool dev)
        {
            if (dev) return this;
            if (Locked) return null;
            if (PlayerValues == null) return this;
            List<int> keep = new List<int>();
            for (int n = 0; n < Values.Length; n++) if (Offers(Values[n], false)) keep.Add(n);
            if (keep.Count == Values.Length) return this;
            if (keep.Count <= 1) return null;
            Func<string[], string[]> only = a => a == null ? null : keep.ConvertAll(n => a[n]).ToArray();
            Opt full = this;
            Opt o = new Opt(Group, Key, Label, Otherwise, only(Values), only(Names), Hint);
            o.Ini = Ini; o.Inis = Inis; o.Env = Env; o.Sets = only(Sets); o.Disabled = Disabled; o.HeldWhy = HeldWhy;
            o.Kind = Kind == Kind.Segments && keep.Count > 3 ? Kind.List : Kind; o.Notes = only(Notes); o.Tags = only(Tags);
            o.Presets = Presets == null ? null : keep.ConvertAll(n => Presets[n]).ToArray();
            o.NamesFor = NamesFor == null ? null : (Func<Store, string[]>)(st => only(full.NamesFor(st)));
            o.Takes = Takes; o.Custom = Custom; o.PlayerValues = PlayerValues; o.Idle = Idle; o.Mode = Mode;
            return o;
        }

        // Whether the row keeps `v`: one of its values, or one it Takes.
        public bool Has(string v)
        {
            return Array.IndexOf(Values, v) >= 0 || (Takes != null && Takes(v));
        }
    }

    // The display's scaling and Windows' text size (1.4: "follows Windows' scaling per display, Windows' text size and
    // High Contrast"). The process is per-monitor DPI aware (Program.Main): Dpi is the scaling of the display the main
    // window is on, set again when the window moves to another (MainForm, WM_DPICHANGED); Text is Windows' "Make text
    // bigger" (Settings > Accessibility > Text size, 100% to 225%), which every font is multiplied by.
    static class Scaling
    {
        static readonly float screen = ScreenDpi();
        public static float Dpi = TestDpi() > 0 ? TestDpi() : screen;
        public static float Text = TextScale();

        static float ScreenDpi()
        {
            try { using (Graphics g = Graphics.FromHwnd(IntPtr.Zero)) return g.DpiX > 0 ? g.DpiX : 96f; }
            catch (Exception) { return 96f; }
        }

        static float TestDpi() { return Env("LARP_LAUNCHER_TEST_DPI", 72f, 480f); }

        // A test's value of a variable between lo and hi (0: not set).
        static float Env(string name, float lo, float hi)
        {
            float v;
            string t = Environment.GetEnvironmentVariable(name);
            return t != null && float.TryParse(t, NumberStyles.Float, CultureInfo.InvariantCulture, out v) && v >= lo && v <= hi ? v : 0f;
        }

        // Whether a test fixed the scaling (LARP_LAUNCHER_TEST_DPI): the display's own is not followed then.
        public static bool Fixed { get { return TestDpi() > 0; } }

        // Windows' text size as a factor (1 to 2.25): HKCU\Software\Microsoft\Accessibility TextScaleFactor (percent),
        // or LARP_LAUNCHER_TEST_TEXT (percent) for a test.
        public static float TextScale()
        {
            float test = Env("LARP_LAUNCHER_TEST_TEXT", 100f, 225f);
            if (test > 0) return test / 100f;
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Accessibility"))
                {
                    object v = k == null ? null : k.GetValue("TextScaleFactor");
                    if (v is int && (int)v >= 100 && (int)v <= 225) return (int)v / 100f;
                }
            }
            catch (Exception) { }
            return 1f;
        }

        [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);

        // The scaling of the display a window is on (Dpi when Windows cannot say, before Windows 10 1607).
        public static float DpiOf(IntPtr window)
        {
            if (Fixed) return Dpi;
            try { uint d = GetDpiForWindow(window); return d > 0 ? d : Dpi; }
            catch (EntryPointNotFoundException) { return Dpi; }
        }

        // A font of `points` as it looks at Dpi (the display's own unless testing), times Windows' text size.
        public static Font Font(string name, float points)
        {
            return new Font(name, points * Dpi / screen * Text);
        }

        public static void Fit(Form f)
        {
            float k = Dpi / 96f;
            Point at = f.Location;
            Size before = f.ClientSize;
            if (Math.Abs(k - 1f) < 0.01f) k = 1f;
            else { f.Scale(new SizeF(k, k)); f.Location = at; }
            // Windows keeps a window within the screen: what does not fit is reached by scrolling.
            Size full = new Size((int)Math.Round(before.Width * k), (int)Math.Round(before.Height * k));
            Rectangle work = Screen.FromPoint(at).WorkingArea;
            int chromeW = f.Width - f.ClientSize.Width, chromeH = f.Height - f.ClientSize.Height;
            if (full.Width + chromeW > work.Width || full.Height + chromeH > work.Height)
            {
                f.Size = new Size(Math.Min(full.Width + chromeW, work.Width), Math.Min(full.Height + chromeH, work.Height));
                f.AutoScroll = true;
                f.AutoScrollMinSize = full;
            }
        }
    }

    class ScaledForm : Form
    {
        bool fitted;

        public ScaledForm()
        {
            Icon mark = Theme.AppIcon();
            if (mark != null) Icon = mark;
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Theme.DarkFrame(Handle);
        }

        protected override void OnLoad(EventArgs e)
        {
            if (!fitted) { fitted = true; Scaling.Fit(this); }
            base.OnLoad(e);
        }
    }

    enum ButtonKind { Primary, Secondary, Ghost }

    // The look of every window: a palette of the theme picked (Settings > Advanced > Theme and Accent colour, 1.4; Dark
    // and orange by default, the look before themes), the fonts, and the drawing helpers the custom-drawn controls below
    // share. Every colour of the launcher is set here (Colours). Sizes given to S() are pixels of a 96-DPI screen.
    static class Theme
    {
        // One neutral ramp, darkest (lightest in Light) at the sidebar. Depth comes from these steps and hairlines,
        // not from shadows. With Windows' High Contrast on, Windows' own colours instead (Colours).
        public static Color Back, Base, Surface, Panel, Raised, Border, BorderHot, Line, Text, Dim, Faint, Accent, OnAccent, PickedTop, PickedBottom, PickedEdge;
        // The outline of what can be clicked, picked or typed in (buttons, lists, segments, sliders, fields): 3:1 against
        // the cards and the page (WCAG 1.4.11; Nipeno's launcher 1.3.4's Edge). Border stays the cards' hairline.
        public static Color Edge;
        // The System page's tags and Further switches' lines with a problem: OK, Warning, Problem.
        public static Color Good, Warn, Bad;
        // The log's panel on the Console page: a step darker than the page.
        public static Color Deep;
        // What a hover mixes in: white on a dark palette, black on Light.
        public static Color Lift;
        // A high-contrast look (Windows' High Contrast, or the High contrast theme): no tints, an outline on the page shown.
        public static bool HighContrast;
        // Windows' High Contrast is on: its colours, whatever the theme; no frame or scroll bars of our own.
        public static bool WindowsContrast;
        // The Light theme: a light frame and Windows' own light scroll bars.
        public static bool Light;

        // The themes and accents, as launcher.ini (theme=, accent=), settings.ini's ui_theme / ui_accent and LARP_THEME /
        // LARP_ACCENT spell them (larp-gpu overlay\theme.rs has the same, in the same order); the theme and accent in use.
        public static readonly string[] Presets = { "dark", "light", "contrast", "oled" };
        public static readonly string[] Accents = { "orange", "blue", "green", "purple", "red", "pink" };
        public static string Preset = "dark", AccentName = "orange";

        // Bahnschrift (Windows' own DIN, there since Windows 10 1709) for the words, Cascadia Mono for figures.
        static readonly string Words = Face("Bahnschrift", "Segoe UI");
        static readonly string Semibold = Face("Bahnschrift SemiBold", "Segoe UI Semibold", "Segoe UI");
        static readonly string MonoFace = Face("Cascadia Mono", "Consolas");
        public static Font Body, Small, Help, Strong, Brand, Title, Mono, Figures;

        static Theme() { Load(); }

        // The theme and accent to use (unknown names: Dark, orange); whether either changed. Load applies them.
        public static bool Use(string preset, string accent)
        {
            preset = Array.IndexOf(Presets, preset) >= 0 ? preset : "dark";
            accent = Array.IndexOf(Accents, accent) >= 0 ? accent : "orange";
            bool changed = preset != Preset || accent != AccentName;
            Preset = preset; AccentName = accent;
            return changed;
        }

        // Whether Windows' High Contrast is on (LARP_LAUNCHER_TEST_HC=1 for a test).
        public static bool WindowsHighContrast() { return SystemInformation.HighContrast || Environment.GetEnvironmentVariable("LARP_LAUNCHER_TEST_HC") == "1"; }

        // The palette and the fonts for the scaling now (Scaling.Dpi, Scaling.Text), the theme (Use) and Windows' High
        // Contrast. Called again when the window moves to a display of another scaling, Windows' text size or contrast
        // changes, or the theme does; the window then makes its controls again.
        public static void Load()
        {
            Colours(Preset, AccentName, WindowsHighContrast());
            Body = Scaling.Font(Words, 9.5f);
            // 9 pt the smallest (12 px at 100%; the 1.4 layout pass: Small was 8.5 pt and Figures 8 pt).
            Small = Scaling.Font(Words, 9f);
            Help = Scaling.Font(Words, 9f);
            Strong = Scaling.Font(Semibold, 10.5f);
            Brand = Scaling.Font(Semibold, 12f);
            Title = Scaling.Font(Words, 19f);
            Mono = Scaling.Font(MonoFace, 9f);
            // Figures beside a name: render sizes, "RTX 50", "default", the values in the sidebar.
            Figures = Scaling.Font(MonoFace, 9f);
        }

        // The colours of theme `preset` with accent `accent`; Windows' own with `windowsContrast`. Dark with orange is the
        // look before themes, colour for colour.
        public static void Colours(string preset, string accent, bool windowsContrast)
        {
            WindowsContrast = windowsContrast;
            HighContrast = windowsContrast || preset == "contrast";
            Light = !windowsContrast && preset == "light";
            Lift = Light ? Color.Black : Color.White;
            if (windowsContrast)
            {
                Back = Base = Surface = Panel = Deep = SystemColors.Window;
                Raised = SystemColors.Control;
                Border = Line = Edge = SystemColors.WindowText;
                BorderHot = PickedEdge = SystemColors.Highlight;
                Text = Dim = SystemColors.WindowText;
                Faint = SystemColors.GrayText;
                Accent = SystemColors.Highlight;
                OnAccent = SystemColors.HighlightText;
                PickedTop = PickedBottom = SystemColors.Window;
                Good = Warn = Bad = SystemColors.WindowText;
                return;
            }
            Back = Color.FromArgb(14, 14, 15);        // the sidebar and the window's frame
            Base = Color.FromArgb(18, 18, 19);        // the page beside it
            Surface = Color.FromArgb(24, 24, 25);     // the cards on the page
            Panel = Color.FromArgb(18, 18, 19);       // fields and lists, set into a card
            Deep = Color.FromArgb(10, 10, 11);
            Raised = Color.FromArgb(36, 36, 38);      // secondary buttons
            Border = Color.FromArgb(40, 40, 42);      // hairlines of cards and fields
            BorderHot = Color.FromArgb(72, 72, 75);
            Line = Color.FromArgb(31, 31, 33);        // hairlines between areas
            Edge = Color.FromArgb(110, 110, 113);
            Text = Color.FromArgb(236, 236, 237);
            Dim = Color.FromArgb(160, 160, 163);
            // Figures beside a value and the tags in lists ("848x480", "MVFG"), disabled text: 4.5:1 on every ground
            // (the 1.4 layout pass; it was 106,106,110, 2.6:1 on a picked segment).
            Faint = Color.FromArgb(147, 147, 151);
            // The one accent, from the flame: Play, and the ring of keyboard focus.
            Accent = Color.FromArgb(244, 138, 46);
            OnAccent = Color.FromArgb(28, 17, 6);     // text on the accent
            // The value picked and the page shown: a small tone step down one neutral, with a hairline.
            PickedTop = Color.FromArgb(44, 44, 46);
            PickedBottom = Color.FromArgb(32, 32, 34);
            PickedEdge = Color.FromArgb(56, 56, 59);
            Good = Color.FromArgb(96, 200, 128);
            Warn = Color.FromArgb(236, 196, 72);
            Bad = Color.FromArgb(240, 96, 88);
            switch (preset)
            {
                case "oled":   // pure black behind everything; the cards a step up, so they still read as cards
                    Back = Base = Panel = Deep = Color.FromArgb(0, 0, 0);
                    Surface = Color.FromArgb(12, 12, 13);
                    Raised = Color.FromArgb(30, 30, 32);
                    Border = Color.FromArgb(36, 36, 38);
                    Line = Color.FromArgb(26, 26, 28);
                    Edge = Color.FromArgb(106, 106, 109);
                    Faint = Color.FromArgb(140, 140, 144);
                    PickedTop = Color.FromArgb(38, 38, 40);
                    PickedBottom = Color.FromArgb(26, 26, 28);
                    PickedEdge = Color.FromArgb(52, 52, 55);
                    break;
                case "light":   // a light grey ramp, white cards, near-black text
                    Back = Color.FromArgb(232, 232, 235);
                    Base = Color.FromArgb(243, 243, 245);
                    Surface = Color.FromArgb(255, 255, 255);
                    Panel = Color.FromArgb(246, 246, 248);
                    Deep = Color.FromArgb(236, 236, 239);
                    Raised = Color.FromArgb(229, 229, 233);
                    Border = Color.FromArgb(214, 214, 219);
                    BorderHot = Color.FromArgb(150, 150, 158);
                    Line = Color.FromArgb(222, 222, 226);
                    Text = Color.FromArgb(24, 24, 27);
                    Dim = Color.FromArgb(84, 84, 92);
                    Edge = Color.FromArgb(128, 128, 134);
                    Faint = Color.FromArgb(94, 94, 102);
                    PickedTop = Color.FromArgb(226, 226, 231);
                    PickedBottom = Color.FromArgb(216, 216, 222);
                    PickedEdge = Color.FromArgb(188, 188, 196);
                    Good = Color.FromArgb(20, 120, 56);
                    Warn = Color.FromArgb(138, 92, 0);
                    Bad = Color.FromArgb(186, 32, 40);
                    break;
                case "contrast":   // black, white and yellow, as the game's panels (Windows' High Contrast off)
                    Back = Base = Surface = Panel = Deep = PickedTop = PickedBottom = Color.FromArgb(0, 0, 0);
                    Raised = Color.FromArgb(20, 20, 20);
                    Border = Edge = Color.FromArgb(255, 255, 255);
                    BorderHot = PickedEdge = Color.FromArgb(255, 224, 0);
                    Line = Color.FromArgb(200, 200, 200);
                    Text = Color.FromArgb(255, 255, 255);
                    Dim = Color.FromArgb(235, 235, 235);
                    Faint = Color.FromArgb(200, 200, 200);
                    Accent = Color.FromArgb(255, 224, 0);
                    OnAccent = Color.FromArgb(0, 0, 0);
                    Good = Color.FromArgb(110, 235, 140);
                    Warn = Color.FromArgb(255, 224, 0);
                    Bad = Color.FromArgb(255, 120, 110);
                    return;   // its accent is always yellow
            }
            if (Light)
                switch (accent)
                {
                    case "blue": Accent = Color.FromArgb(0, 95, 204); break;
                    case "green": Accent = Color.FromArgb(0, 122, 61); break;
                    case "purple": Accent = Color.FromArgb(112, 64, 204); break;
                    case "red": Accent = Color.FromArgb(196, 30, 40); break;
                    case "pink": Accent = Color.FromArgb(194, 24, 106); break;
                    default: Accent = Color.FromArgb(176, 74, 0); break;
                }
            else
                switch (accent)
                {
                    case "blue": Accent = Color.FromArgb(77, 163, 255); break;
                    case "green": Accent = Color.FromArgb(61, 214, 140); break;
                    case "purple": Accent = Color.FromArgb(179, 140, 255); break;
                    case "red": Accent = Color.FromArgb(255, 107, 107); break;
                    case "pink": Accent = Color.FromArgb(255, 102, 168); break;
                }
            // Text on the accent: white on Light's darker accents; on the bright ones a near-black of the accent's hue.
            if (Light) OnAccent = Color.White;
            else if (accent != "orange") OnAccent = Mix(Color.Black, Accent, 0.12);
        }

        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr window, int attribute, ref int value, int size);
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)] static extern int SetWindowTheme(IntPtr window, string app, string ids);

        // The first of the font families that is installed.
        static string Face(params string[] names)
        {
            foreach (string name in names)
            {
                try
                {
                    using (Font f = new Font(name, 9f))
                        if (string.Equals(f.Name, name, StringComparison.OrdinalIgnoreCase)) return name;
                }
                catch (Exception) { }
            }
            return "Segoe UI";
        }

        // Pixels of a 96-DPI layout at the display's scaling (for what is drawn, not placed).
        public static int S(int pixels) { return (int)Math.Round(pixels * Scaling.Dpi / 96f); }

        public static Color Mix(Color a, Color b, double share)
        {
            return Color.FromArgb(
                (int)Math.Round(a.R + (b.R - a.R) * share),
                (int)Math.Round(a.G + (b.G - a.G) * share),
                (int)Math.Round(a.B + (b.B - a.B) * share));
        }

        // The colour behind a control: its nearest parent's that is not see-through.
        public static Color Behind(Control c)
        {
            while (c != null)
            {
                if (c.BackColor.A == 255) return c.BackColor;
                c = c.Parent;
            }
            return Back;
        }

        // A path through `pts` with every corner rounded off by `radius` (closed: the first and last too).
        // Each corner is cut back along both of its edges and joined by a curve through the cut points.
        public static GraphicsPath Rounded(PointF[] pts, float radius, bool closed)
        {
            Func<PointF, PointF, PointF> toward = (from, to) =>
            {
                float dx = to.X - from.X, dy = to.Y - from.Y, len = (float)Math.Sqrt(dx * dx + dy * dy);
                float t = len < 0.001f ? 0f : Math.Min(radius, len / 2) / len;
                return new PointF(from.X + dx * t, from.Y + dy * t);
            };
            GraphicsPath path = new GraphicsPath();
            int n = pts.Length;
            bool started = !closed;
            PointF last = pts[0];
            for (int i = closed ? 0 : 1; i < (closed ? n : n - 1); i++)
            {
                PointF at = pts[i], a = toward(at, pts[(i - 1 + n) % n]), b = toward(at, pts[(i + 1) % n]);
                if (started) path.AddLine(last, a);
                // The quadratic curve a-at-b, as the cubic GDI+ draws.
                path.AddBezier(a, new PointF(a.X + (at.X - a.X) * 2 / 3, a.Y + (at.Y - a.Y) * 2 / 3),
                    new PointF(b.X + (at.X - b.X) * 2 / 3, b.Y + (at.Y - b.Y) * 2 / 3), b);
                started = true;
                last = b;
            }
            if (closed) path.CloseFigure(); else path.AddLine(last, pts[n - 1]);
            return path;
        }

        public static GraphicsPath Round(Rectangle r, int radius)
        {
            GraphicsPath p = new GraphicsPath();
            int d = Math.Max(2, Math.Min(2 * radius, Math.Min(r.Width, r.Height)));
            p.AddArc(r.X, r.Y, d, d, 180, 90);
            p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            p.CloseFigure();
            return p;
        }

        // A rounded box; Color.Empty leaves the fill or the edge out.
        public static void FillRound(Graphics g, Rectangle r, int radius, Color fill, Color edge)
        {
            if (r.Width < 2 || r.Height < 2) return;
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (GraphicsPath p = Round(r, radius))
            {
                if (!fill.IsEmpty) using (SolidBrush b = new SolidBrush(fill)) g.FillPath(b, p);
                if (!edge.IsEmpty) using (Pen pen = new Pen(edge)) g.DrawPath(pen, p);
            }
            g.SmoothingMode = was;
        }

        static PointF At(Rectangle r, double u, double v)
        {
            return new PointF(r.X + (float)(r.Width * u), r.Y + (float)(r.Height * v));
        }

        // The mark as the windows' icon: a flame on a flat tile of the accent colour, its core cut out.
        public static void Logo(Graphics g, Rectangle r)
        {
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            Rectangle tile = new Rectangle(r.X, r.Y, r.Width - 1, r.Height - 1);
            using (GraphicsPath p = Round(tile, Math.Max(2, r.Width * 10 / 40)))
            using (SolidBrush b = new SolidBrush(Accent))
                g.FillPath(b, p);
            Flame(g, r, OnAccent, Accent);
            g.SmoothingMode = was;
        }

        // The flame of the mark in `ink`, its core in `core`, drawn in a square r (the flame takes its middle half).
        public static void Flame(Graphics g, Rectangle r, Color inkColor, Color coreColor)
        {
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (GraphicsPath flame = new GraphicsPath())
            using (SolidBrush ink = new SolidBrush(inkColor))
            {
                flame.AddBezier(At(r, 0.54, 0.15), At(r, 0.60, 0.33), At(r, 0.78, 0.43), At(r, 0.76, 0.62));
                flame.AddBezier(At(r, 0.76, 0.62), At(r, 0.74, 0.78), At(r, 0.63, 0.86), At(r, 0.50, 0.86));
                flame.AddBezier(At(r, 0.50, 0.86), At(r, 0.36, 0.86), At(r, 0.24, 0.77), At(r, 0.24, 0.62));
                flame.AddBezier(At(r, 0.24, 0.62), At(r, 0.24, 0.50), At(r, 0.31, 0.44), At(r, 0.35, 0.35));
                flame.AddBezier(At(r, 0.35, 0.35), At(r, 0.38, 0.43), At(r, 0.42, 0.47), At(r, 0.46, 0.46));
                flame.AddBezier(At(r, 0.46, 0.46), At(r, 0.44, 0.35), At(r, 0.47, 0.23), At(r, 0.54, 0.15));
                flame.CloseFigure();
                g.FillPath(ink, flame);
            }
            using (GraphicsPath core = new GraphicsPath())
            using (SolidBrush glow = new SolidBrush(coreColor))
            {
                core.AddBezier(At(r, 0.51, 0.55), At(r, 0.56, 0.62), At(r, 0.62, 0.66), At(r, 0.61, 0.72));
                core.AddBezier(At(r, 0.61, 0.72), At(r, 0.60, 0.78), At(r, 0.55, 0.80), At(r, 0.50, 0.80));
                core.AddBezier(At(r, 0.50, 0.80), At(r, 0.44, 0.80), At(r, 0.39, 0.77), At(r, 0.39, 0.71));
                core.AddBezier(At(r, 0.39, 0.71), At(r, 0.39, 0.64), At(r, 0.47, 0.62), At(r, 0.51, 0.55));
                core.CloseFigure();
                g.FillPath(glow, core);
            }
            g.SmoothingMode = was;
        }

        // The value picked, the page shown: a tone step down one neutral, with a hairline.
        public static void FillPicked(Graphics g, Rectangle r, int radius)
        {
            if (r.Width < 2 || r.Height < 2) return;
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (GraphicsPath p = Round(r, radius))
            using (LinearGradientBrush b = new LinearGradientBrush(new Rectangle(r.X, r.Y - 1, r.Width, r.Height + 2), PickedTop, PickedBottom, 90f))
            using (Pen edge = new Pen(PickedEdge))
            {
                g.FillPath(b, p);
                g.DrawPath(edge, p);
            }
            g.SmoothingMode = was;
        }

        // A page's line icon, drawn on a 24-unit grid into the square r with a 1.5 stroke (lucide's shapes).
        public static void PageIcon(Graphics g, string name, Rectangle r, Color ink)
        {
            float k = r.Width / 24f, x0 = r.X, y0 = r.Y;
            Func<float, float, PointF> p = (x, y) => new PointF(x0 + x * k, y0 + y * k);
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (Pen pen = new Pen(ink, 1.5f * Scaling.Dpi / 96f))
            {
                pen.StartCap = pen.EndCap = LineCap.Round; pen.LineJoin = LineJoin.Round;
                Action<float, float, float, float> line = (a, b, c, d) => g.DrawLine(pen, p(a, b), p(c, d));
                // A line through points, its corners rounded; closed back to its start or not.
                Action<bool, PointF[]> shape = (closed, pts) => { using (GraphicsPath gp = Rounded(pts, 2f * k, closed)) g.DrawPath(pen, gp); };
                Action<float, float, float, float, float> box = (x, y, w, h, rad) =>
                {
                    using (GraphicsPath gp = new GraphicsPath())
                    {
                        float dd = 2 * rad * k;
                        PointF o = p(x, y);
                        float ww = w * k, hh = h * k;
                        gp.AddArc(o.X, o.Y, dd, dd, 180, 90); gp.AddArc(o.X + ww - dd, o.Y, dd, dd, 270, 90);
                        gp.AddArc(o.X + ww - dd, o.Y + hh - dd, dd, dd, 0, 90); gp.AddArc(o.X, o.Y + hh - dd, dd, dd, 90, 90);
                        gp.CloseFigure();
                        g.DrawPath(pen, gp);
                    }
                };
                switch (name)
                {
                    case "Game":   // a pad
                        box(2, 6, 20, 12, 5);
                        line(6, 12, 10, 12); line(8, 10, 8, 14);
                        line(15, 13, 15.01f, 13); line(18, 11, 18.01f, 11);
                        break;
                    case "Display":   // a monitor
                        box(2, 3, 20, 14, 2);
                        line(8, 21, 16, 21); line(12, 17, 12, 21);
                        break;
                    case "Upscaling":   // arrows out to the corners
                        shape(false, new PointF[] { p(15, 3), p(21, 3), p(21, 9) });
                        shape(false, new PointF[] { p(9, 21), p(3, 21), p(3, 15) });
                        line(21, 3, 14, 10); line(3, 21, 10, 14);
                        break;
                    case "Frame generation":   // frames stacked
                        shape(true, new PointF[] { p(12, 2), p(22, 7), p(12, 12), p(2, 7) });
                        shape(false, new PointF[] { p(2, 12), p(12, 17), p(22, 12) });
                        shape(false, new PointF[] { p(2, 17), p(12, 22), p(22, 17) });
                        break;
                    case "Picture":   // an image
                        box(3, 3, 18, 18, 2);
                        g.DrawEllipse(pen, x0 + 7 * k, y0 + 7 * k, 4 * k, 4 * k);
                        shape(false, new PointF[] { p(21, 15), p(16, 10), p(5, 21) });
                        break;
                    case "Controls":   // a mouse
                        box(5, 2, 14, 20, 7);
                        line(12, 6, 12, 10);
                        break;
                    case "Folders":   // a folder
                        shape(true, new PointF[] { p(3, 4), p(9, 4), p(11, 7), p(21, 7), p(21, 19), p(3, 19) });
                        break;
                    case "Play":   // a play triangle
                        shape(true, new PointF[] { p(7, 4), p(20, 12), p(7, 20) });
                        break;
                    case "System":   // a chip with its pins
                        box(6, 6, 12, 12, 2);
                        line(9, 2, 9, 6); line(15, 2, 15, 6); line(9, 18, 9, 22); line(15, 18, 15, 22);
                        line(2, 9, 6, 9); line(2, 15, 6, 15); line(18, 9, 22, 9); line(18, 15, 22, 15);
                        break;
                    case "Add-ons":   // a box with a plus
                        box(3, 3, 18, 18, 3);
                        line(12, 8, 12, 16); line(8, 12, 16, 12);
                        break;
                    case "Saves":   // a disk
                        shape(true, new PointF[] { p(4, 3), p(17, 3), p(21, 7), p(21, 21), p(4, 21) });
                        shape(false, new PointF[] { p(8, 3), p(8, 8), p(15, 8), p(15, 3) });
                        box(8, 13, 9, 8, 1);
                        break;
                    case "Console":   // a terminal
                        box(2, 4, 20, 16, 2);
                        shape(false, new PointF[] { p(6, 9), p(9, 12), p(6, 15) });
                        line(12, 15, 17, 15);
                        break;
                    default:   // sliders
                        line(21, 4, 14, 4); line(10, 4, 3, 4); line(14, 2, 14, 6);
                        line(21, 12, 12, 12); line(8, 12, 3, 12); line(8, 10, 8, 14);
                        line(21, 20, 16, 20); line(12, 20, 3, 20); line(16, 18, 16, 22);
                        break;
                }
            }
            g.SmoothingMode = was;
        }

        static Icon appIcon;
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint count);

        // The windows' icon: the exe's own (the DILIH logo, build-launcher.ps1 -win32icon), else the mark drawn
        // here (null if neither can be had).
        public static Icon AppIcon()
        {
            if (appIcon != null) return appIcon;
            try
            {
                IntPtr[] large = new IntPtr[1];
                if (ExtractIconEx(Application.ExecutablePath, 0, large, null, 1) > 0 && large[0] != IntPtr.Zero)
                    return appIcon = Icon.FromHandle(large[0]);
                using (Bitmap b = new Bitmap(32, 32))
                {
                    using (Graphics g = Graphics.FromImage(b)) Logo(g, new Rectangle(0, 0, 32, 32));
                    appIcon = Icon.FromHandle(b.GetHicon());
                }
            }
            catch (Exception) { }
            return appIcon;
        }

        // A dark title bar (a light one in Light) in the window's own colour, where Windows has one (10 from 1809, 11).
        // With Windows' High Contrast, Windows' own frame: a window themed before is put back.
        public static void DarkFrame(IntPtr window)
        {
            try
            {
                int on = WindowsContrast || Light ? 0 : 1;
                if (DwmSetWindowAttribute(window, 20, ref on, 4) != 0) DwmSetWindowAttribute(window, 19, ref on, 4);
                int colour = WindowsContrast ? unchecked((int)0xFFFFFFFF) : Back.R | Back.G << 8 | Back.B << 16;   // DWMWA_COLOR_DEFAULT
                DwmSetWindowAttribute(window, 35, ref colour, 4);   // the caption (Windows 11)
            }
            catch (Exception) { }
        }

        // Dark scroll bars for a control of this program, where Windows has them.
        public static void DarkScroll(Control c) { DarkScroll(c.Handle); }

        public static void DarkScroll(IntPtr window)
        {
            if (WindowsContrast || Light) return;
            try { SetWindowTheme(window, "DarkMode_Explorer", null); }
            catch (Exception) { }
        }

        public static Button Button(string text, bool accent)
        {
            return Button(text, accent ? ButtonKind.Primary : ButtonKind.Secondary);
        }

        public static Button Button(string text, ButtonKind kind)
        {
            FlatButton b = new FlatButton(kind);
            b.Text = text;
            b.Font = kind == ButtonKind.Primary ? Strong : Body;
            b.Height = kind == ButtonKind.Primary ? 34 : 32;
            return b;
        }

        // A fold's switch ("More ▸", "Details ▸"): a small Ghost button, reached with Tab, pressed with Space or Enter,
        // named for a screen reader (1.4 review: it was a label, mouse only; as 1.3.4). Fold sets its text and size.
        public static Button FoldButton(string name)
        {
            Button b = Button("", ButtonKind.Ghost);
            b.Font = Small;
            b.AccessibleName = name;
            return b;
        }

        public static void Fold(Button b, string text, bool open)
        {
            b.Text = text;
            b.Size = new Size(TextRenderer.MeasureText(text, b.Font).Width + S(16), b.Font.Height + S(8));
            b.AccessibleDescription = open ? "Open: press to fold it away." : "Folded: press to show it.";
        }

        public static Label Label(string text, Font font, Color color)
        {
            Label l = new Label();
            l.Text = text; l.Font = font; l.ForeColor = color; l.BackColor = Color.Transparent; l.AutoSize = true;
            l.UseMnemonic = false;
            return l;
        }

        // Pixels of the display back to the 96-DPI layout's (a label's measured size, for placing it).
        public static int Unscaled(int pixels) { return (int)Math.Round(pixels * 96f / Scaling.Dpi); }

        // A label set beside a control of `height` at `y`, its text centred on the control's.
        public static Label RowLabel(string text, int x, int y, int height)
        {
            Label l = Label(text, Body, Text);
            l.Location = new Point(x, y + (height - Unscaled(l.PreferredHeight)) / 2);
            return l;
        }

        // A value's name, and the figures after its " · " (a render size) set smaller in the mono face. Returns
        // where the text ends.
        public static int DrawName(Graphics g, string name, Font font, Rectangle r, Color ink, Color figures, TextFormatFlags flags)
        {
            int dot = name.IndexOf(" · ", StringComparison.Ordinal);
            if (dot < 0)
            {
                TextRenderer.DrawText(g, name, font, r, ink, flags | TextFormatFlags.EndEllipsis);
                return r.X + TextRenderer.MeasureText(g, name, font, Size.Empty, flags).Width;
            }
            string head = name.Substring(0, dot), tail = name.Substring(dot + 3);
            int w = TextRenderer.MeasureText(g, head, font, Size.Empty, flags).Width;
            TextRenderer.DrawText(g, head, font, new Rectangle(r.X, r.Y, Math.Min(w, r.Width), r.Height), ink, flags);
            int x = r.X + w + S(8);
            if (x >= r.Right) return r.Right;
            TextRenderer.DrawText(g, tail, Figures, new Rectangle(x, r.Y + 1, r.Right - x, r.Height), figures, flags | TextFormatFlags.EndEllipsis);
            return x + TextRenderer.MeasureText(g, tail, Figures, Size.Empty, flags).Width;
        }

        // The width DrawName takes.
        public static int NameWidth(string name, Font font)
        {
            const TextFormatFlags tight = TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int dot = name.IndexOf(" · ", StringComparison.Ordinal);
            if (dot < 0) return TextRenderer.MeasureText(name, font, Size.Empty, tight).Width;
            return TextRenderer.MeasureText(name.Substring(0, dot), font, Size.Empty, tight).Width + S(8) + TextRenderer.MeasureText(name.Substring(dot + 3), Figures, Size.Empty, tight).Width;
        }
    }

    // A flat button with rounded corners: the primary one filled with the accent, a secondary one grey,
    // a ghost one text only until the mouse is over it.
    class FlatButton : Button
    {
        readonly ButtonKind kind;
        bool hover, down;
        public bool PlayMark;   // a play triangle before the text

        public FlatButton(ButtonKind kind)
        {
            this.kind = kind;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            FlatStyle = FlatStyle.Flat;
            FlatAppearance.BorderSize = 0;
        }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; down = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnMouseDown(MouseEventArgs e) { if (e.Button == MouseButtons.Left) down = true; Invalidate(); base.OnMouseDown(e); }
        protected override void OnMouseUp(MouseEventArgs e) { down = false; Invalidate(); base.OnMouseUp(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Color fill, edge, ink;
            if (kind == ButtonKind.Primary)
            {
                fill = down ? Theme.Mix(Theme.Accent, Color.Black, 0.14) : hover ? Theme.Mix(Theme.Accent, Theme.Lift, 0.16) : Theme.Accent;
                edge = fill; ink = Theme.OnAccent;
            }
            else if (kind == ButtonKind.Secondary)
            {
                fill = down ? Theme.Panel : hover ? Theme.Mix(Theme.Raised, Theme.Lift, 0.08) : Theme.Raised;
                edge = hover ? Theme.Mix(Theme.Edge, Theme.Lift, 0.2) : Theme.Edge; ink = Theme.Text;
            }
            else
            {
                fill = down ? Theme.Panel : hover ? Theme.Raised : behind;
                edge = fill; ink = hover ? Theme.Text : Theme.Dim;
            }
            if (!Enabled)
            {
                fill = kind == ButtonKind.Ghost ? behind : Theme.Mix(behind, Theme.Raised, 0.5);
                edge = fill; ink = Theme.Faint;
            }
            Rectangle box = new Rectangle(0, 0, Width - 1, Height - 1);
            Theme.FillRound(g, box, Theme.S(8), fill, edge);
            if (Focused && ShowFocusCues)
                Theme.FillRound(g, Rectangle.Inflate(box, -Theme.S(3), -Theme.S(3)), Theme.S(4), Color.Empty, kind == ButtonKind.Primary ? Theme.OnAccent : Theme.Accent);
            TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            Size text = TextRenderer.MeasureText(g, Text, Font, new Size(int.MaxValue, int.MaxValue), flags);
            int mark = PlayMark ? Theme.S(12) : 0, gap = PlayMark ? Theme.S(9) : 0;
            int left = Math.Max(Theme.S(6), (Width - mark - gap - text.Width) / 2);
            if (PlayMark)
            {
                int half = Theme.S(7), mid = Height / 2;
                SmoothingMode was = g.SmoothingMode;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                // Filled, then traced with a round-joined pen of the same ink: the corners come out soft, not cut.
                float trace = Theme.S(1) * 1.5f, inset = trace / 2;
                using (SolidBrush b = new SolidBrush(ink))
                using (Pen p = new Pen(ink, trace) { LineJoin = LineJoin.Round })
                using (GraphicsPath tri = Theme.Rounded(new PointF[] { new PointF(left + inset, mid - half + inset), new PointF(left + mark - inset, mid), new PointF(left + inset, mid + half - inset) }, Theme.S(4), true))
                {
                    g.FillPath(b, tri);
                    g.DrawPath(p, tri);
                }
                g.SmoothingMode = was;
            }
            TextRenderer.DrawText(g, Text, Font, new Rectangle(left + mark + gap, 0, Width - left - mark - gap - Theme.S(4), Height), ink, flags | TextFormatFlags.EndEllipsis);
        }
    }

    // The mouse wheel on a row's control: it changes the value only while the control has the focus.
    static class Wheel
    {
        public static bool Takes(bool focused) { return focused; }
    }

    // What a row's control tells the panel: which of the row's values is picked.
    interface IPick
    {
        int Picked { get; set; }
        // The row does nothing with the others as they are (Opt.Idle): drawn faint, still focusable and editable (as
        // 1.3.4's dim rows; 1.4 review: a disabled row was skipped by Tab and a screen reader).
        bool Dimmed { get; set; }
        event EventHandler PickedChanged;
    }

    // A drop-down list drawn in the theme's colours: the field, and in the open list each value's name, its
    // tag ("default", "RTX 50"), a line about it and a mark on the one picked.
    class ThemedCombo : ComboBox, IPick
    {
        readonly Opt row;
        bool hover;
        int inUse = -1;   // the value picked when the list opened (while it is open SelectedIndex follows the mouse)
        public event EventHandler PickedChanged;
        public int Picked { get { return SelectedIndex; } set { SelectedIndex = value; } }
        bool dimmed;
        public bool Dimmed { get { return dimmed; } set { if (dimmed != value) { dimmed = value; Invalidate(); } } }

        [StructLayout(LayoutKind.Sequential)]
        struct ComboInfo { public int Size; public Rectangle Item, Button; public int State; public IntPtr Combo, Edit, List; }
        [DllImport("user32.dll")] static extern bool GetComboBoxInfo(IntPtr combo, ref ComboInfo info);

        public ThemedCombo(Opt row)
        {
            this.row = row;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            DropDownStyle = ComboBoxStyle.DropDownList;
            DrawMode = DrawMode.OwnerDrawVariable;
            FlatStyle = FlatStyle.Flat;
            IntegralHeight = false;
            BackColor = Theme.Panel; ForeColor = Theme.Text; Font = Theme.Body;
            // (An owner-drawn list's height is its row's and 6 pixels: the scaling of the form leaves it alone.)
            ItemHeight = Theme.S(28) - 6;
            Items.AddRange(row.Names);
        }

        // The open list is a window of its own: dark scroll bars and edge for it too.
        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            ComboInfo i = new ComboInfo();
            i.Size = Marshal.SizeOf(typeof(ComboInfo));
            if (GetComboBoxInfo(Handle, ref i)) Theme.DarkScroll(i.List);
        }

        [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr window, int message, IntPtr wparam, IntPtr lparam);

        // A wheel over the closed list without the focus scrolls the page instead of changing the value (1.4).
        protected override void WndProc(ref Message m)
        {
            if (m.Msg == 0x020A && !DroppedDown && !Wheel.Takes(Focused) && Parent != null)
            {
                SendMessage(Parent.Handle, m.Msg, m.WParam, m.LParam);
                return;
            }
            base.WndProc(ref m);
        }

        string Note(int i) { return row.Notes != null ? row.Notes[i] : null; }

        // A value's tag: the row's own for it, and "default" on the default.
        string TagOf(int i)
        {
            string tag = row.Tags != null ? row.Tags[i] : null;
            return row.Values[i] != row.Otherwise ? tag : tag == null ? "default" : tag + ", default";
        }

        protected override void OnMeasureItem(MeasureItemEventArgs e) { e.ItemHeight = Theme.S(e.Index >= 0 && Note(e.Index) != null ? 46 : 32); }
        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
        protected override void OnDropDownClosed(EventArgs e) { Invalidate(); base.OnDropDownClosed(e); }

        protected override void OnSelectedIndexChanged(EventArgs e)
        {
            Invalidate();
            base.OnSelectedIndexChanged(e);
            if (PickedChanged != null) PickedChanged(this, e);
        }

        // The list is as wide as its longest row and as high as all of them.
        protected override void OnDropDown(EventArgs e)
        {
            int widest = Width, high = 2;
            for (int i = 0; i < Items.Count; i++)
            {
                int name = Theme.NameWidth(row.Names[i], Font);
                if (TagOf(i) != null) name += TextRenderer.MeasureText(TagOf(i), Theme.Figures).Width + Theme.S(12);
                int note = Note(i) != null ? TextRenderer.MeasureText(Note(i), Theme.Small).Width : 0;
                widest = Math.Max(widest, Math.Max(name, note) + Theme.S(52));
                high += GetItemHeight(i);
            }
            DropDownWidth = widest;
            DropDownHeight = high;
            inUse = SelectedIndex;
            Invalidate();
            base.OnDropDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            bool lit = Enabled && (hover || Focused || DroppedDown);
            Color fill = !Enabled ? Theme.Mix(behind, Theme.Panel, 0.45) : hover || DroppedDown ? Theme.Mix(Theme.Panel, Theme.Lift, 0.04) : Theme.Panel;
            Color edge = !Enabled ? Theme.Mix(behind, Theme.Border, 0.6) : Focused && ShowFocusCues && !DroppedDown ? Theme.Accent : lit ? Theme.Mix(Theme.Edge, Theme.Lift, 0.2) : Theme.Edge;
            Theme.FillRound(g, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), fill, edge);
            int arrow = Theme.S(28);
            if (SelectedIndex >= 0)
                Theme.DrawName(g, row.Names[SelectedIndex], Font, new Rectangle(Theme.S(12), 0, Width - Theme.S(12) - arrow, Height),
                    Enabled && !dimmed ? Theme.Text : Theme.Faint, Theme.Faint, TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding);
            float cx = Width - arrow / 2f - Theme.S(1), cy = Height / 2f, a = Theme.S(5);
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (Pen pen = new Pen(!Enabled ? Theme.Faint : lit ? Theme.Text : Theme.Dim, Theme.S(2)))
            {
                pen.StartCap = LineCap.Round; pen.EndCap = LineCap.Round; pen.LineJoin = LineJoin.Round;
                using (GraphicsPath chevron = Theme.Rounded(new PointF[] { new PointF(cx - a, cy - a / 2), new PointF(cx, cy + a / 2), new PointF(cx + a, cy - a / 2) }, Theme.S(2), false))
                    g.DrawPath(pen, chevron);
            }
            g.SmoothingMode = was;
        }

        protected override void OnDrawItem(DrawItemEventArgs e)
        {
            if (e.Index < 0) return;
            Graphics g = e.Graphics;
            Rectangle r = e.Bounds;
            using (SolidBrush b = new SolidBrush(Theme.Panel)) g.FillRectangle(b, r);
            if ((e.State & DrawItemState.Selected) != 0)
                Theme.FillPicked(g, new Rectangle(r.X + Theme.S(4), r.Y + Theme.S(2), r.Width - Theme.S(8) - 1, r.Height - Theme.S(4) - 1), Theme.S(6));
            const TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            string note = Note(e.Index), tag = TagOf(e.Index);
            // The name's line: the whole row, or its upper part over the line about it.
            Rectangle line = note == null ? r : new Rectangle(r.X, r.Y + Theme.S(4), r.Width, Theme.S(22));
            int x = r.X + Theme.S(12);
            int end = Theme.DrawName(g, row.Names[e.Index], Font, new Rectangle(x, line.Y, r.Right - x - Theme.S(36), line.Height), Theme.Text, Theme.Dim, flags);
            if (tag != null)
                TextRenderer.DrawText(g, tag, Theme.Figures, new Rectangle(end + Theme.S(12), line.Y + 1, Math.Max(0, r.Right - end - Theme.S(48)), line.Height), Theme.Faint, flags | TextFormatFlags.EndEllipsis);
            if (note != null)
                TextRenderer.DrawText(g, note, Theme.Small, new Rectangle(x, r.Y + Theme.S(24), r.Width - Theme.S(48), Theme.S(18)), Theme.Dim, flags | TextFormatFlags.EndEllipsis);
            if (e.Index != inUse) return;
            // A tick on the value in use.
            float cx = r.Right - Theme.S(20), cy = r.Y + r.Height / 2f, u = Theme.S(1);
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (Pen pen = new Pen(Theme.Text, Theme.S(2)))
            {
                pen.StartCap = LineCap.Round; pen.EndCap = LineCap.Round; pen.LineJoin = LineJoin.Round;
                using (GraphicsPath tick = Theme.Rounded(new PointF[] { new PointF(cx - 5 * u, cy), new PointF(cx - u, cy + 4 * u), new PointF(cx + 6 * u, cy - 4 * u) }, 1.5f * u, false))
                    g.DrawPath(pen, tick);
            }
            g.SmoothingMode = was;
        }
    }

    // A row's control that is not a list: the mouse, the arrow keys and the wheel pick one of the row's values.
    abstract class Picker : Control, IPick
    {
        protected readonly Opt Row;
        protected int Hover = -1;
        int picked;
        public event EventHandler PickedChanged;
        bool dimmed;
        public bool Dimmed { get { return dimmed; } set { if (dimmed != value) { dimmed = value; Invalidate(); } } }

        protected Picker(Opt row)
        {
            Row = row;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            TabStop = true;
            Font = Theme.Body;
        }

        public int Picked
        {
            get { return picked; }
            set
            {
                value = Math.Max(0, Math.Min(Row.Values.Length - 1, value));
                if (value == picked) return;
                picked = value;
                Invalidate();
                AccessibilityNotifyClients(AccessibleEvents.ValueChange, -1);
                if (PickedChanged != null) PickedChanged(this, EventArgs.Empty);
            }
        }

        // For screen readers: the row's name (AccessibleName, set by OptionsPanel.Make) and the value picked; the arrow
        // keys change it, as a slider's do.
        protected override AccessibleObject CreateAccessibilityInstance()
        {
            return new Spoken(this, AccessibleRole.Slider, delegate { return Row.Names[Math.Max(0, Math.Min(Row.Names.Length - 1, picked))]; });
        }

        // The value at x (-1: none there).
        protected abstract int At(int x);
        // What the wheel turned up does: the value before (a list's way) or the next (a slider's).
        protected virtual int WheelUp { get { return -1; } }

        protected override bool IsInputKey(Keys key) { return key == Keys.Left || key == Keys.Right || base.IsInputKey(key); }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Left) Picked--;
            else if (e.KeyCode == Keys.Right) Picked++;
            else if (e.KeyCode == Keys.Home) Picked = 0;
            else if (e.KeyCode == Keys.End) Picked = Row.Values.Length - 1;
            base.OnKeyDown(e);
        }

        // The wheel changes the value only while the control has the focus (1.4): a wheel turned over it while the page
        // scrolls past goes on to the page (Windows passes a wheel no control took to the parent).
        protected override void OnMouseWheel(MouseEventArgs e)
        {
            if (!Wheel.Takes(Focused)) { base.OnMouseWheel(e); return; }
            Picked += e.Delta > 0 ? WheelUp : -WheelUp;
            HandledMouseEventArgs h = e as HandledMouseEventArgs;
            if (h != null) h.Handled = true;
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            Focus();
            if (e.Button == MouseButtons.Left && At(e.X) >= 0) Picked = At(e.X);
            base.OnMouseDown(e);
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            int at = At(e.X);
            if (e.Button == MouseButtons.Left && at >= 0) Picked = at;
            if (at != Hover) { Hover = at; Invalidate(); }
            base.OnMouseMove(e);
        }

        protected override void OnMouseLeave(EventArgs e) { Hover = -1; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
    }

    // A few values side by side, the one picked lit: for a row of two to four short values.
    class Segmented : Picker
    {
        public Segmented(Opt row) : base(row) { }

        protected override int At(int x) { return Math.Max(0, Math.Min(Row.Values.Length - 1, x * Row.Values.Length / Math.Max(1, Width))); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Theme.FillRound(g, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), Enabled ? Theme.Panel : Theme.Mix(behind, Theme.Panel, 0.45),
                !Enabled ? Theme.Mix(behind, Theme.Border, 0.6) : Focused && ShowFocusCues ? Theme.Accent : Theme.Edge);
            const TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int n = Row.Values.Length;
            for (int i = 0; i < n; i++)
            {
                // Inset 2 in a field of radius 8: the segment's corners are 6.
                Rectangle seg = Rectangle.FromLTRB(i * Width / n + Theme.S(2), Theme.S(2), (i + 1) * Width / n - Theme.S(2) - 1, Height - Theme.S(2) - 1);
                if (i == Picked && Enabled) Theme.FillPicked(g, seg, Theme.S(6));
                else if (i == Picked) Theme.FillRound(g, seg, Theme.S(6), Theme.Mix(behind, Theme.Raised, 0.5), Color.Empty);
                else if (i == Hover && Enabled) Theme.FillRound(g, seg, Theme.S(6), Theme.Mix(Theme.Panel, Theme.Raised, 0.5), Color.Empty);
                // The name, and after it the value's tag, smaller, in the figures' face.
                string tag = Row.Tags != null ? Row.Tags[i] : null;
                int name = TextRenderer.MeasureText(g, Row.Names[i], Font, Size.Empty, flags).Width;
                int after = tag == null ? 0 : TextRenderer.MeasureText(g, tag, Theme.Figures, Size.Empty, flags).Width + Theme.S(8);
                int x = seg.X + (seg.Width - name - after) / 2;
                TextRenderer.DrawText(g, Row.Names[i], Font, new Rectangle(x, 0, name, Height), !Enabled || Dimmed ? Theme.Faint : i == Picked ? Theme.Text : Theme.Dim, flags);
                if (tag != null) TextRenderer.DrawText(g, tag, Theme.Figures, new Rectangle(x + name + Theme.S(8), 1, after, Height), Theme.Faint, flags);
            }
        }
    }

    // A strength: a track with a stop for each of the row's values, and the picked one's name beside it.
    class Slider : Picker
    {
        public Slider(Opt row) : base(row) { }

        protected override int WheelUp { get { return 1; } }

        int First { get { return Theme.S(10); } }
        int Last { get { return Width - Theme.S(126); } }
        int Stop(int i) { return First + i * (Last - First) / (Row.Values.Length - 1); }

        protected override int At(int x)
        {
            if (x > Last + Theme.S(12)) return -1;
            return Math.Max(0, Math.Min(Row.Values.Length - 1, (int)Math.Round((x - First) * (Row.Values.Length - 1) / (double)(Last - First))));
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(Theme.Behind(Parent));
            g.SmoothingMode = SmoothingMode.AntiAlias;
            int mid = Height / 2, zero = Array.IndexOf(Row.Values, Row.Otherwise);
            Color lit = Enabled && !Dimmed ? Theme.Dim : Theme.Faint;
            using (Pen track = new Pen(Enabled ? Theme.Edge : Theme.Mix(Theme.Behind(Parent), Theme.Border, 0.6), Theme.S(4)))
            using (Pen filled = new Pen(lit, Theme.S(4)))
            using (SolidBrush dot = new SolidBrush(Theme.Faint))
            using (SolidBrush thumb = new SolidBrush(!Enabled || (Dimmed && Hover < 0 && !Focused) ? Theme.Faint : Hover >= 0 || Focused ? Theme.Lift : Theme.Text))
            using (Pen ring = new Pen(Theme.Accent, Theme.S(2)))
            {
                track.StartCap = track.EndCap = filled.StartCap = filled.EndCap = LineCap.Round;
                g.DrawLine(track, First, mid, Last, mid);
                // Lit from the default's stop (Off) to the thumb.
                if (Picked != zero) g.DrawLine(filled, Stop(zero), mid, Stop(Picked), mid);
                for (int i = 0; i < Row.Values.Length; i++)
                    if (i != Picked) g.FillEllipse(dot, Stop(i) - Theme.S(1), mid - Theme.S(1), Theme.S(2), Theme.S(2));
                int r = Theme.S(7);
                g.FillEllipse(thumb, Stop(Picked) - r, mid - r, 2 * r, 2 * r);
                if (Enabled && Focused && ShowFocusCues) g.DrawEllipse(ring, Stop(Picked) - r, mid - r, 2 * r, 2 * r);
            }
            TextRenderer.DrawText(g, Row.Names[Picked], Font, new Rectangle(Last + Theme.S(18), 0, Width - Last - Theme.S(18), Height),
                !Enabled || Dimmed ? Theme.Faint : Picked == zero ? Theme.Dim : Theme.Text, TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding);
        }
    }

    // A text box in a rounded field (the box itself has no border of its own).
    class FieldBox : Panel
    {
        public readonly TextBox Box = new TextBox();

        public FieldBox(bool lines)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.Panel;
            Box.BorderStyle = BorderStyle.None;
            Box.BackColor = Theme.Panel; Box.ForeColor = Theme.Text; Box.Font = Theme.Body;
            Box.Multiline = lines;
            Box.Enter += delegate { Invalidate(); };
            Box.Leave += delegate { Invalidate(); };
            Box.HandleCreated += delegate { Theme.DarkScroll(Box); };
            Controls.Add(Box);
        }

        // (Placed here, not by the form's scaling: a one-line box is as high as its font.)
        protected override void OnLayout(LayoutEventArgs e)
        {
            base.OnLayout(e);
            int side = Theme.S(12);
            if (Box.Multiline) Box.SetBounds(side, Theme.S(6), Width - side - Theme.S(4), Height - 2 * Theme.S(6));
            else Box.SetBounds(side, (Height - Box.Height) / 2, Width - 2 * side, Box.Height);
        }

        protected override void OnClick(EventArgs e) { Box.Focus(); base.OnClick(e); }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), Theme.Panel, Box.Focused && !Box.ReadOnly ? Theme.Accent : Theme.Edge);
        }
    }

    // A plain area of the window: the sidebar (a hairline on its right edge, and across it at Rules) or the
    // page beside it.
    class Area : Panel
    {
        readonly bool right;
        public int[] Rules = new int[0];   // rows of hairlines across, in pixels of the 96-DPI layout

        public Area(Color back, bool right)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = back;
            this.right = right;
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(BackColor);
            using (Pen p = new Pen(Theme.Line, 1))
            {
                if (right) e.Graphics.DrawLine(p, Width - 1, 0, Width - 1, Height);
                foreach (int y in Rules) e.Graphics.DrawLine(p, 0, Theme.S(y), Width - (right ? 1 : 0), Theme.S(y));
            }
        }
    }

    // A card: a rounded surface a step above the page, with a hairline edge. What it holds sits on Surface.
    // The page's scrolling panel (1.4 layout pass): it scrolls up and down only. A control getting the focus is
    // scrolled into view vertically (WinForms' own also moved the page sideways when the control was wider than the
    // view, leaving a horizontal scroll bar under the page).
    class PagePanel : Panel
    {
        public event Action Fit;   // its client size changed outside a layout (a scroll bar came or went)

        protected override Point ScrollToControl(Control active)
        {
            Point p = base.ScrollToControl(active);
            return new Point(0, p.Y);
        }

        protected override void OnClientSizeChanged(EventArgs e)
        {
            base.OnClientSizeChanged(e);
            if (Fit != null) Fit();
        }
    }

    class Card : Panel
    {
        public Card()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.Surface;
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(14), Theme.Surface, Theme.Border);
        }
    }

    // A page's entry in the sidebar: its icon, its name and (if any) the value it is set to, in figures. The
    // page shown sits on the picked step.
    class NavButton : Control
    {
        bool hover, current;
        string meta = "";
        public event EventHandler Picked;

        public NavButton(string text)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            Text = text; Font = Theme.Body; TabStop = true;
            Cursor = Cursors.Hand;
            AccessibleName = text;
        }

        // For screen readers: a tab, with the value beside it ("3 changed").
        protected override AccessibleObject CreateAccessibilityInstance() { return new Spoken(this, AccessibleRole.PageTab, delegate { return meta; }); }

        public bool Current { get { return current; } set { current = value; Invalidate(); } }
        public string Meta { get { return meta; } set { if (value != meta) { meta = value ?? ""; Invalidate(); } } }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left && Picked != null) Picked(this, e);
            base.OnMouseDown(e);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if ((e.KeyCode == Keys.Enter || e.KeyCode == Keys.Space) && Picked != null) Picked(this, e);
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Rectangle box = new Rectangle(0, 0, Width - 1, Height - 1);
            if (current) Theme.FillPicked(g, box, Theme.S(8));
            else if (hover) Theme.FillRound(g, box, Theme.S(8), Theme.Mix(behind, Theme.PickedBottom, 0.6), Color.Empty);
            if (Focused && ShowFocusCues) Theme.FillRound(g, box, Theme.S(8), Color.Empty, Theme.Accent);
            bool lit = current || hover;
            int icon = Theme.S(18);
            Theme.PageIcon(g, Text, new Rectangle(Theme.S(12), (Height - icon) / 2, icon, icon), lit ? Theme.Text : Theme.Dim);
            const TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int metaW = meta.Length == 0 ? 0 : TextRenderer.MeasureText(g, meta, Theme.Figures, Size.Empty, flags).Width;
            if (metaW > 0) TextRenderer.DrawText(g, meta, Theme.Figures, new Rectangle(Width - Theme.S(12) - metaW, 1, metaW, Height), Theme.Faint, flags);
            int x = Theme.S(40);
            TextRenderer.DrawText(g, Text, Font, new Rectangle(x, 0, Width - x - Theme.S(12) - (metaW > 0 ? metaW + Theme.S(8) : 0), Height), lit ? Theme.Text : Theme.Dim, flags | TextFormatFlags.EndEllipsis);
        }
    }

    // A row's help, short and scannable (1.4): why it is greyed out first (when it is), what it does (its first
    // sentence), its default ("Recommended: ...") and a few facts as bullets, and the rest of its text behind "More".
    static class HelpText
    {
        public const string F10 = " Also in the game's F10 menu: a change made there shows here.";

        // `text`'s first sentence (two when the first is short) and the rest ("" for none).
        public static string Split(string text, out string rest)
        {
            text = (text ?? "").Trim();
            int end = SentenceEnd(text, 0);
            if (end > 0 && end < 50) { int next = SentenceEnd(text, end + 1); if (next > 0 && next < 200) end = next; }
            if (end < 0 || end >= text.Length - 1) { rest = ""; return text; }
            rest = text.Substring(end + 1).Trim();
            return text.Substring(0, end + 1).Trim();
        }

        // Where the sentence from `from` ends (a full stop, question or exclamation mark before a space; not a decimal
        // point); -1 none.
        static int SentenceEnd(string text, int from)
        {
            for (int i = from; i < text.Length - 1; i++)
                if ((text[i] == '.' || text[i] == '?' || text[i] == '!') && text[i + 1] == ' ' && !(i > 0 && char.IsDigit(text[i - 1]) && i + 2 < text.Length && char.IsDigit(text[i + 2])))
                    return i;
            return -1;
        }

        // The first sentences of `rest` (up to `most`, each short enough to scan) as bullets; what is left stays in `rest`.
        public static List<string> Bullets(ref string rest, int most)
        {
            List<string> bullets = new List<string>();
            while (bullets.Count < most && rest.Length > 0)
            {
                string after, one = Split1(rest, out after);
                if (one.Length > 130) break;
                bullets.Add(one);
                rest = after;
            }
            return bullets;
        }

        static string Split1(string text, out string rest)
        {
            int end = SentenceEnd(text, 0);
            if (end < 0) { rest = ""; return text.Trim(); }
            rest = text.Substring(end + 1).Trim();
            return text.Substring(0, end + 1).Trim();
        }

        // Why row `o` is greyed out now (null: it is not): held or not there on this PC (Disabled), else what makes it
        // do nothing with the other rows as they are (Idle).
        public static string Why(Opt o, Store s)
        {
            if (o.Disabled != null) return o.Disabled;
            return o.Idle == null ? null : o.Idle(s);
        }

        // The parts of row `o`'s help: the reason it is greyed out (null: it is not), what it does, its lines (the
        // default, the value now and its note, a few facts), whether F10 has it too, and the rest of its text.
        public static void For(Opt o, Store s, out string why, out string summary, out List<string> lines, out bool f10, out string rest)
        {
            string hint = o.Hint ?? "";
            f10 = hint.Contains(F10) || o.Ini != null || o.Inis != null;
            summary = Split(hint.Replace(F10, ""), out rest);
            why = Why(o, s);
            if (why != null) why = (o.Disabled != null ? "Greyed out: " : "Does nothing now: ") + why;
            string[] names = o.NamesFor != null ? o.NamesFor(s) : o.Names;
            int now = Array.IndexOf(o.Values, o.Of(s)), def = Array.IndexOf(o.Values, Defaults.Of(o, s));
            lines = new List<string>();
            if (def >= 0) lines.Add("Recommended: " + Short(names[def]) + ".");
            if (now >= 0 && now != def) lines.Add("• Now: " + Short(names[now]) + (o.Notes != null && o.Notes[now] != null ? ": " + o.Notes[now] : "."));
            foreach (string b in Bullets(ref rest, 3)) lines.Add("• " + b);
        }

        static string Short(string name) { int dot = name.IndexOf(" · ", StringComparison.Ordinal); return dot < 0 ? name : name.Substring(0, dot); }
    }

    // What the setting in hand does (1.4, as the reference design has it): its name with "Also in F10" and More at the
    // right; why it is greyed out (if it is); a short line; "Recommended: ..." and a few bullets; More for the rest.
    // Docked under the page it is as tall as its text (never cut off: it says when its height changed, and the window
    // lays it out again); as a column beside the page it keeps the height it is given.
    class HelpPane : Card
    {
        public const string Hint = "Select a setting to read what it does. A dot marks one not at its default; a right click puts it back.";
        readonly Label heading, tag, why, body, lines, extra;
        readonly Button more;
        bool open;
        // A column beside the page: as tall as its text (Natural) up to the room the window gives it (Shell.Relayout),
        // the text scrolling inside when longer (1.4 layout pass; it was the window's height whatever the text).
        public bool Column;
        public int Natural;   // the height its text wants at this width
        bool arranging, again;
        public event Action Resized;

        public HelpPane()
        {
            AccessibleName = "Help";
            heading = Theme.Label("", Theme.Strong, Theme.Text);
            tag = Theme.Label("Also in F10", Theme.Figures, Theme.Faint);
            more = Theme.FoldButton("More");
            Theme.Fold(more, "More ▸", false);
            more.Click += delegate { open = !open; Arrange(); };
            why = Theme.Label("", Theme.Help, Theme.Warn);
            body = Theme.Label("", Theme.Body, Theme.Text);
            lines = Theme.Label("", Theme.Small, Theme.Dim);
            extra = Theme.Label("", Theme.Small, Theme.Dim);
            foreach (Label l in new Label[] { heading, tag, why, body, lines, extra }) Controls.Add(l);
            Controls.Add(more);
            Set("Settings", Hint);
        }

        // In pixels of the 96-DPI layout (the old pages' Place; the window places it in its own pixels now).
        public void Place(int x, int y, int width, int height) { SetBounds(x, y, width, height); Arrange(); }

        public void Set(string title, string text)
        {
            string rest, summary = HelpText.Split(text, out rest);
            Show(title, null, summary, new List<string>(), false, rest);
        }

        // Row `o`'s help, with what greys it out first.
        public void Row(Opt o, Store s)
        {
            string w, summary, rest;
            List<string> l;
            bool f10;
            HelpText.For(o, s, out w, out summary, out l, out f10, out rest);
            Show(o.Label, w, summary, l, f10, rest);
        }

        // What it shows now, for the tests: the title, why, the line, the lines and the rest.
        public string Shown { get { return heading.Text + "|" + why.Text + "|" + body.Text + "|" + lines.Text + "|" + extra.Text; } }

        void Show(string title, string whyText, string summary, List<string> said, bool f10, string rest)
        {
            heading.Text = title;
            why.Text = whyText ?? "";
            body.Text = summary ?? "";
            lines.Text = string.Join("\n", said.ToArray());
            tag.Visible = f10;
            tag.Tag = f10;
            extra.Text = rest ?? "";
            open = false;
            Arrange();
        }

        protected override void OnResize(EventArgs e) { base.OnResize(e); Arrange(); }

        // The parts one under the other at this width; docked, the card as tall as they are. A new size while they are
        // placed (Resized lays the window out again, which can give the card another width) places them again after.
        void Arrange()
        {
            if (arranging) { again = true; return; }
            arranging = true;
            try
            {
                for (int n = 0; n < 4; n++)
                {
                    again = false;
                    ArrangeParts();
                    if (!again) break;
                }
            }
            finally { arranging = false; }
        }

        void ArrangeParts()
        {
            int pad = Theme.S(22), w = Math.Max(Theme.S(80), Width - 2 * pad - (Column && VerticalScroll.Visible ? SystemInformation.VerticalScrollBarWidth : 0));
            int y = Theme.S(18) + (Column ? AutoScrollPosition.Y : 0), top = y;
            Theme.Fold(more, open ? "Less ▾" : "More ▸", open);
            bool hasMore = extra.Text.Length > 0;
            more.Visible = hasMore;
            int right = Width - pad;
            if (hasMore) { more.Location = new Point(right - more.Width, y - Theme.S(2)); right = more.Left - Theme.S(16); }
            bool f10 = tag.Tag is bool && (bool)tag.Tag;
            tag.Visible = f10;
            if (f10) { tag.Location = new Point(right - tag.PreferredWidth, y + Theme.S(3)); right = tag.Left - Theme.S(12); }
            heading.MaximumSize = new Size(Math.Max(Theme.S(60), right - pad), 0);
            heading.Location = new Point(pad, y);
            y += heading.PreferredSize.Height + Theme.S(12);
            Action<Label, bool, int> put = delegate(Label l, bool on, int after)
            {
                bool shown = on && l.Text.Length > 0;
                l.Visible = shown;
                if (!shown) return;
                l.MaximumSize = new Size(w, 0);
                l.Location = new Point(pad, y);
                y += l.PreferredSize.Height + after;
            };
            put(why, true, Theme.S(6));
            put(body, true, Theme.S(6));
            put(lines, true, Theme.S(4));
            put(extra, open, Theme.S(4));
            int want = y - top + Theme.S(32), before = Natural;
            Natural = want;
            if (!Column) { AutoScroll = false; if (Height != want) { Height = want; if (Resized != null) Resized(); } return; }
            bool scroll = want > Height;
            if (AutoScroll != scroll) { AutoScroll = scroll; if (!scroll) AutoScrollPosition = Point.Empty; }
            if (scroll) AutoScrollMinSize = new Size(0, want);
            if (want != before && Resized != null) Resized();
        }
    }

    // The mark beside the name: the flame alone, in the accent, its core cut out.
    class LogoBox : Control
    {
        public LogoBox()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            TabStop = false;
            AccessibleName = "dilih-stable logo"; AccessibleRole = AccessibleRole.Graphic;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Color behind = Theme.Behind(Parent);
            e.Graphics.Clear(behind);
            // The flame is 0.71 of its square's height: a square of 1.4 times the box fills the box's height.
            int side = Math.Min(Width, Height), big = side * 7 / 5;
            Theme.Flame(e.Graphics, new Rectangle((side - big) / 2, (side - big) / 2, big, big), Theme.Accent, behind);
        }
    }

    // The rows of options: a label and the row's control each (a list, segments or a slider). A dot before a row says
    // it is not at its default; a right click on a row puts it back to its default. A row that does nothing with the
    // other rows as they are (Opt.Idle) or is held (Opt.Disabled) is greyed out, its help saying why first.
    class OptionsPanel : Panel
    {
        // The render-value warning's question (RenderMarks): a pop-up with Cancel the default; the launcher tests
        // answer it themselves, so no window waits on a click.
        public static Func<IWin32Window, string, string, bool> AskRender = delegate (IWin32Window owner, string text, string title)
        {
            return Ask.Show(owner, new Question { Title = title, Does = text, Go = "Apply anyway", Stay = "Keep the old value",
                Undo = "Pick the old value again, or right-click the row for its default." });
        };

        readonly Store store;
        readonly Opt[] options;
        readonly Dictionary<string, IPick> picks = new Dictionary<string, IPick>();
        bool filling;
        readonly HelpPane help;   // the card with the text of the setting in hand: the window's
        readonly ToolTip tips = new ToolTip();
        readonly Dictionary<string, Label> labels = new Dictionary<string, Label>();
        // Each row as it is shown (Opt.Shown: null while it is locked and Developer mode is off; else the row, or a
        // copy with only the values a player's run takes).
        readonly Dictionary<string, Opt> shown = new Dictionary<string, Opt>();
        // The rows not at their default (a dot before them), and where each shown row's line is (for the dots and the
        // help under the mouse).
        readonly Dictionary<string, bool> moved = new Dictionary<string, bool>();
        readonly List<KeyValuePair<Opt, Rectangle>> lines = new List<KeyValuePair<Opt, Rectangle>>();
        // In pixels of a 96-DPI screen at 100% text, scaled by H, Pitch and LabelW.
        public const int LabelWidth = 140, RowHeight = 28, RowPitch = 36, LabelGap = 8, DotWidth = 14;
        readonly Action changed;
        // After the rows were laid out again with another height (a locked row shown or hidden): by how much.
        public event Action<int> HeightChanged;

        // A row's height at the scaling and text size now: at least its 28 pixels, more for a larger text.
        public static int H { get { return Math.Max(Theme.S(RowHeight), Theme.Body.Height + Theme.S(10)); } }
        // From one row's top to the next one's.
        public static int Pitch { get { return H + Theme.S(RowPitch - RowHeight); } }
        // The labels' column in a panel `width` wide (the dot's gutter included): 140 pixels, wider for a larger text,
        // never more than 45% of the panel.
        public static int LabelW(int width) { return Math.Min(width * 45 / 100, (int)Math.Round(Theme.S(LabelWidth) * Math.Max(1f, Scaling.Text * 0.9f))); }
        // A panel of `rows` rows: its height.
        public static int HeightFor(int rows) { return rows == 0 ? 0 : rows * Pitch - (Pitch - H); }

        // `changed`: after a row's new value is in the store. Every window's panel writes the game's
        // settings.ini there (a panel that did not lost its choice to the file's old value: Advanced, 1.2.x).
        public OptionsPanel(Store store, HelpPane help, int width, Opt[] list, Action changed)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            this.store = store;
            this.help = help;
            this.changed = changed;
            options = list;
            BackColor = Theme.Surface;
            Width = width;
            foreach (Opt o in options)
            {
                Opt row = o;
                Label l = Theme.Label(o.Label, Theme.Body, Theme.Text);
                MouseEventHandler reset = delegate(object sender, MouseEventArgs e)
                {
                    Opt now = shown[row.Key];
                    Control c = (Control)picks[row.Key];
                    if (e.Button == MouseButtons.Right && c.Enabled && now != null) picks[row.Key].Picked = Array.IndexOf(now.Values, Defaults.Of(row, store));
                };
                l.MouseUp += reset;
                l.MouseEnter += delegate { Explain(row); };
                Controls.Add(l);
                labels[o.Key] = l;
                shown[o.Key] = null;
                Make(o, o.Shown(Settings.Dev(store)), reset);
            }
            Resize += delegate { Lay(); };
            Lay();
            Fill();
        }

        // The rows, as given (Reset page puts these back).
        public Opt[] Rows { get { return options; } }

        void Explain(Opt o) { if (help != null) help.Row(o, store); }

        // The control of row `o` for `view` (its shown copy), in place of the one it had.
        void Make(Opt o, Opt view, MouseEventHandler reset)
        {
            IPick old;
            if (picks.TryGetValue(o.Key, out old)) { Controls.Remove((Control)old); ((Control)old).Dispose(); }
            Opt row = view ?? o;
            Control c = row.Kind == Kind.Slider ? new Slider(row) : row.Kind == Kind.Segments ? (Control)new Segmented(row) : new ThemedCombo(row);
            IPick pick = (IPick)c;
            Speak.Name(c, o.Label, o.Hint);
            pick.PickedChanged += delegate { OnPick(row, pick.Picked); };
            c.Enter += delegate { Explain(o); };
            c.MouseEnter += delegate { Explain(o); };
            c.MouseUp += reset;
            Controls.Add(c);
            picks[o.Key] = pick;
            shown[o.Key] = view;
            c.Tag = reset;
            Shade(o);
        }

        // A disabled control gets no mouse: the panel under it does, and says which row is there. Over a row's dot its
        // tooltip names the default (as 1.3.4).
        string dotTip;
        protected override void OnMouseMove(MouseEventArgs e)
        {
            base.OnMouseMove(e);
            string tip = null;
            foreach (KeyValuePair<Opt, Rectangle> line in lines)
                if (line.Value.Contains(e.Location))
                {
                    Explain(line.Key);
                    if (OnDot(line, e.Location)) tip = DotTip(line.Key);
                    break;
                }
            if (tip != dotTip) { dotTip = tip; tips.SetToolTip(this, tip); }
        }

        // A right click on a row's dot puts the row back to its default, as on its label.
        protected override void OnMouseUp(MouseEventArgs e)
        {
            base.OnMouseUp(e);
            foreach (KeyValuePair<Opt, Rectangle> line in lines)
                if (OnDot(line, e.Location)) { ((MouseEventHandler)((Control)picks[line.Key.Key]).Tag)(this, e); break; }
        }

        // Whether `at` is on the dot of `line` (shown only while the row is off its default), a little wider than the dot.
        bool OnDot(KeyValuePair<Opt, Rectangle> line, Point at)
        {
            bool on;
            if (!moved.TryGetValue(line.Key.Key, out on) || !on || !line.Value.Contains(at)) return false;
            int x = LabelW(Width) - Theme.S(9);
            return Math.Abs(at.X - x) <= Theme.S(7);
        }

        // The dot's tooltip: the default by name.
        public string DotTip(Opt o)
        {
            Opt view = shown[o.Key] ?? o;
            string[] names = view.NamesFor != null ? view.NamesFor(store) : view.Names;
            int def = Array.IndexOf(view.Values, Defaults.Of(o, store));
            return "Not the default" + (def >= 0 && def < names.Length ? " (" + names[def].Split(new string[] { " · " }, StringSplitOptions.None)[0] + ")" : "") + ". A right click puts it back.";
        }
        public string DotTip(string key) { return DotTip(Array.Find(options, o => o.Key == key)); }

        // The rows shown (Opt.Shown) one under the other at the panel's width; the panel as tall as they are.
        void Lay()
        {
            bool dev = Settings.Dev(store);
            int y = 0, n = 0, h = H, pitch = Pitch, labelW = LabelW(Width), dot = Theme.S(DotWidth), gap = Theme.S(LabelGap);
            lines.Clear();
            SuspendLayout();
            foreach (Opt o in options)
            {
                // A row of the other control mode (Settings.ShownIn) is not shown either.
                Opt view = Settings.ShownIn(o, store) ? o.Shown(dev) : null;
                Opt had = shown[o.Key];
                if (view != null && (had == null || had.Values.Length != view.Values.Length))
                    Make(o, view, (MouseEventHandler)((Control)picks[o.Key]).Tag);
                else shown[o.Key] = view;
                Control c = (Control)picks[o.Key];
                Label l = labels[o.Key];
                c.Visible = l.Visible = view != null;
                if (view == null) continue;
                // A label wider than its column ("Render scale (upscaler off)") is set smaller and wrapped onto two
                // lines inside the column (its words in brackets on the second line).
                int room = labelW - dot, rowH = h;
                l.Font = Theme.Body; l.Text = o.Label; l.AutoSize = true;
                if (l.PreferredWidth > room)
                {
                    // Never cut off: the row as tall as the wrapped label needs (a larger text size).
                    l.AutoSize = false;
                    l.Font = Theme.Small;
                    int open = o.Label.IndexOf(" (", StringComparison.Ordinal);
                    if (open > 0) l.Text = o.Label.Substring(0, open) + "\n" + o.Label.Substring(open + 1);
                    l.TextAlign = ContentAlignment.MiddleLeft;
                    int need = TextRenderer.MeasureText(l.Text, l.Font, new Size(room, 0), TextFormatFlags.WordBreak).Height + Theme.S(4);
                    rowH = Math.Max(h, need);
                    l.SetBounds(0, y, room, rowH);
                }
                else l.Location = new Point(0, y + (h - l.PreferredHeight) / 2);
                c.SetBounds(labelW, y + (rowH - h) / 2, Math.Max(Theme.S(60), Width - labelW), h);
                lines.Add(new KeyValuePair<Opt, Rectangle>(o, new Rectangle(0, y, Width, rowH)));
                y += pitch + rowH - h;
                n++;
            }
            ResumeLayout();
            int was = Height;
            Height = n == 0 ? 0 : y - (pitch - h);
            if (Height != was && HeightChanged != null && IsHandleCreated) HeightChanged(Height - was);
            Invalidate();
        }

        // The dots before the rows not at their default.
        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(BackColor);
            int r = Math.Max(1, Theme.S(2));
            System.Drawing.Drawing2D.SmoothingMode was = e.Graphics.SmoothingMode;
            e.Graphics.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            using (SolidBrush b = new SolidBrush(Theme.Dim))
                foreach (KeyValuePair<Opt, Rectangle> line in lines)
                {
                    bool on;
                    if (moved.TryGetValue(line.Key.Key, out on) && on)
                        e.Graphics.FillEllipse(b, LabelW(Width) - Theme.S(9) - r, line.Value.Y + line.Value.Height / 2 - r, 2 * r, 2 * r);
                }
            e.Graphics.SmoothingMode = was;
        }

        // Row `o` as HelpText.Why says now: held or not on this PC (Disabled) greyed out and disabled; doing nothing with
        // the others as they are (Idle) dimmed but enabled, reached with Tab, its reason read first by a screen reader
        // (as 1.3.4); else as it is. The label's tooltip says why.
        void Shade(Opt o)
        {
            string why = HelpText.Why(o, store);
            IPick pick = picks[o.Key];
            Control c = (Control)pick;
            bool off = o.Disabled != null;
            if (c.Enabled != !off) c.Enabled = !off;
            pick.Dimmed = why != null && !off;
            string about = Speak.First(o.Hint);
            c.AccessibleDescription = why == null ? about : (off ? "Greyed out: " : "Does nothing now: ") + why + (about != null ? " " + about : "");
            Label l = labels[o.Key];
            l.ForeColor = why == null ? Theme.Text : Theme.Faint;
            tips.SetToolTip(l, why);
        }

        // What the controls show, from the store (and the names that depend on another row, made again); the rows
        // greyed out and the dots as the values are now.
        public void Fill()
        {
            filling = true;
            foreach (Opt o in options)
            {
                Opt view = shown[o.Key];
                moved[o.Key] = view != null && Defaults.Moved(o, store);
                Shade(o);
                if (view == null) continue;
                IPick pick = picks[o.Key];
                if (view.NamesFor != null) view.Names = view.NamesFor(store);
                int at = Array.IndexOf(view.Values, o.Of(store));
                pick.Picked = at < 0 && view.Custom != null ? Array.IndexOf(view.Values, "custom") : at;
                ((Control)pick).Invalidate();
            }
            filling = false;
            Invalidate();
        }

        void OnPick(Opt o, int at)
        {
            if (filling || at < 0) return;
            string v = o.Values[at];
            if (v == "custom" && o.Custom != null)
            {
                v = o.Custom(o.Of(store));
                if (v == null) { Fill(); return; }
            }
            // A render value the consoles don't use asks first, Cancel the default (RenderMarks); Cancel keeps the old.
            string warn = RenderMarks.Warning(o, v);
            if (warn != null && !AskRender(FindForm(), warn, o.Label)) { Fill(); return; }
            store.Set(o.Key, v);
            store.Save();
            Explain(o);
            changed();
        }

        // The rows shown or hidden again after Developer mode changed (a locked row: Opt.Shown) or the control mode did
        // (Settings.ShownIn), and greyed out or not again (a row's Disabled changed: the Controls page, by the pad found).
        public void Grey()
        {
            Lay();
            foreach (Opt o in options) Shade(o);
        }

        // A row's control, by the row's key: which value it shows, and picking one as the player does.
        public int Picked(string key) { return picks[key].Picked; }
        public void Pick(string key, int at) { picks[key].Picked = at; }
        // Whether a row is greyed out and whether it shows its dot, as the window shows them.
        public bool Greyed(string key) { return !((Control)picks[key]).Enabled || picks[key].Dimmed; }
        // Whether a row's control can be reached with Tab (a dimmed row can; a held one cannot).
        public bool Focusable(string key) { Control c = (Control)picks[key]; return c.Enabled && c.TabStop; }
        public string Described(string key) { return ((Control)picks[key]).AccessibleDescription; }
        public bool Dotted(string key) { bool on; return moved.TryGetValue(key, out on) && on; }
    }
}
