// The System tab's checks (1.4): "All good" or "N to fix" at the top, an OK / Warning / Problem tag on each. Always:
// the graphics driver, the game's files, the replacement shaders and (NVIDIA) the shader heap. Check this PC adds what
// makes the game slow or crash: hardware-accelerated GPU scheduling, integrated graphics, the page file, free disk,
// overlays that hook into games, controller remappers that double a pad's input, and a card with little memory. A check
// with a fix names it; every fix says what it changes and asks first; administrator rights only where Windows needs them
// (HAGS, the page file, the NVIDIA profile).
// What is read (Facts) and what is judged (Judge) are apart, so the rules are tested without this PC.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;

namespace Larp
{
    static class SystemChecks
    {
        public const string Ok = "OK", Warning = "Warning", Problem = "Problem", NotKnown = "Not known";

        // A check's result: its name, what was found, its level, why it matters (for a warning or a problem) and its fix
        // (null: none; else one of the Fix* names the System tab knows).
        public class Check { public string Name, Value, Level, Why, Fix, FixName; public bool Pending; }

        public const string FixWinDev = "windev", FixGame = "game", FixHeap = "heap", FixHags = "hags", FixGpu = "gpu", FixPageFile = "pagefile", FixClean = "clean", FixMemory = "memory";
        // Not a fix: opens the Texture detail row (Settings > Graphics) and changes nothing.
        public const string FixTextures = "textures";

        // What the checks read of this PC. Full: Check this PC's too.
        public class Facts
        {
            public bool Full;
            public string Card, Driver, Larp, GameExe, ShaderReplace, Heap, CacheDir;
            public DateTime DriverDate;
            public double CardGb, RamGb, CommitGb;
            public int ShaderFiles = -1;   // files in bin\shader-replace (an older version's leftovers); -1: no folder
            public int? Hags;              // HwSchMode: 2 on, 1 off, null not set
            public bool? WinDev;           // Windows Developer Mode (WinDevMode.On; null: not known)
            public bool? PageAuto;         // Windows manages the page file's size
            public List<string> Present = new List<string>();
            public string GpuPreference;   // Windows' graphics setting for the program Play starts ("GpuPreference=2;"), null none
            public string CpuBuild;        // the program Play starts and why (CpuLevel.Choice.Line), null: no larp.exe
            public List<KeyValuePair<string, double>> Free = new List<KeyValuePair<string, double>>();   // drive, GB free
            public List<string> Overlays = new List<string>();
            public string HookedRun = "";                        // when that run started (RunTime), "" if not known
            public List<string> Hooked = new List<string>();   // overlays larp found in the last run's game (its log)
            public List<string> Remappers = new List<string>();
            public bool Steam;             // Steam is running (its Steam Input can remap a controller too)
            public string Textures = "full";   // the Texture detail row's value
            public DateTime Now = DateTime.Now;
            // The parts read (Read): those still out, those not back in time, and how long each took (ms). Lock the facts.
            public List<Step> Steps = new List<Step>();
            public HashSet<string> Pending = new HashSet<string>(), Missed = new HashSet<string>();
            public Dictionary<string, long> Took = new Dictionary<string, long>();
        }

        // Overlays and recorders that hook into every game's frames, by their process names. Not Discord, OBS and NVIDIA's
        // overlay (1.4 test: Discord was warned for with its overlay off; NVIDIA Overlay runs on every PC with the NVIDIA
        // app): they run without hooking a game, so larp says when their DLL is really in the game (larp-gpu hooks.rs;
        // Hooked, from the newest log).
        static readonly string[,] Hooks = {
            { "RTSS", "RivaTuner Statistics Server" }, { "RTSSHooksLoader64", "RivaTuner Statistics Server" }, { "MSIAfterburner", "MSI Afterburner" },
            { "Overwolf", "Overwolf" },
            { "medal", "Medal" }, { "GameBar", "Xbox Game Bar" }, { "FPSMonitor", "FPS Monitor" }, { "Bandicam", "Bandicam" } };

        // The overlays larp found hooked into the game in log `path` (its "overlay hooked into the game: <name> (<dll>)"
        // WARNs), each once; none for no log.
        public static List<string> Hooked(string path)
        {
            const string Mark = "overlay hooked into the game: ";
            List<string> found = new List<string>();
            if (path == null) return found;
            try
            {
                using (FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader r = new StreamReader(fs))
                {
                    string line;
                    while ((line = r.ReadLine()) != null)
                    {
                        int at = line.IndexOf(Mark, StringComparison.Ordinal);
                        if (at < 0) continue;
                        string rest = line.Substring(at + Mark.Length);
                        int cut = rest.IndexOf(" (", StringComparison.Ordinal);
                        string name = cut > 0 ? rest.Substring(0, cut) : rest;
                        if (!found.Contains(name)) found.Add(name);
                    }
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return found;
        }

        // When the run of log `path` started, from its name (larp-yyyyMMdd-HHmmss.log), as "14 Dec 18:25"; "" for
        // another name. The Overlays check says it, so an old run's overlay does not read as one there now (#417).
        public static string RunTime(string path)
        {
            DateTime t;
            string name = path == null ? "" : Path.GetFileNameWithoutExtension(path);
            return name.StartsWith("larp-", StringComparison.Ordinal)
                && DateTime.TryParseExact(name.Substring(5), "yyyyMMdd-HHmmss", System.Globalization.CultureInfo.InvariantCulture, System.Globalization.DateTimeStyles.None, out t)
                ? t.ToString("d MMM HH:mm", System.Globalization.CultureInfo.InvariantCulture) : "";
        }

        // The overlays among running processes `names` (each once, in Hooks' order).
        public static List<string> OverlaysIn(IEnumerable<string> names)
        {
            List<string> found = new List<string>();
            HashSet<string> running = new HashSet<string>(names, StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < Hooks.GetLength(0); i++)
                if (running.Contains(Hooks[i, 0]) && !found.Contains(Hooks[i, 1])) found.Add(Hooks[i, 1]);
            return found;
        }

        // Controller remappers, by their process names (from Nipeno's launcher 1.3.4, PR #2): each puts a virtual controller
        // (or keys and mouse) beside the real pad, which larp reads too, so a press counts twice or goes missing.
        static readonly string[,] RemapperNames = {
            { "DS4Windows", "DS4Windows" }, { "DSX", "DSX" }, { "reWASDEngine", "reWASD" }, { "reWASDTray", "reWASD" },
            { "x360ce", "x360ce" }, { "x360ce_x64", "x360ce" }, { "InputMapper", "InputMapper" }, { "JoyToKey", "JoyToKey" },
            { "BetterJoyForCemu", "BetterJoy" }, { "BetterJoy", "BetterJoy" },
            { "XOutput", "XOutput" }, { "antimicrox", "AntiMicroX" } };

        // The remappers among running processes `names` (each once, in RemapperNames' order).
        public static List<string> RemappersIn(IEnumerable<string> names)
        {
            List<string> found = new List<string>();
            HashSet<string> running = new HashSet<string>(names, StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < RemapperNames.GetLength(0); i++)
                if (running.Contains(RemapperNames[i, 0]) && !found.Contains(RemapperNames[i, 1])) found.Add(RemapperNames[i, 1]);
            return found;
        }

        static string Cap(string s) { return s.Length == 0 ? s : char.ToUpperInvariant(s[0]) + s.Substring(1); }

        // An integrated graphics chip, by its name: Intel's other than Arc, and AMD's Radeon Graphics / Vega in a processor.
        public static bool Integrated(string name)
        {
            if (name == null) return false;
            if (name.IndexOf("Intel", StringComparison.OrdinalIgnoreCase) >= 0) return name.IndexOf("Arc", StringComparison.OrdinalIgnoreCase) < 0;
            return Regex.IsMatch(name, @"Radeon\(TM\) Graphics|Radeon Graphics|Vega \d+ Graphics|Radeon \d{3}M\b", RegexOptions.IgnoreCase);
        }

        // Cards known to lack the ray tracing larp needs (DirectX ray tracing tier 1.1), by name: NVIDIA GeForce GTX / GT / MX
        // (GTX 16 and older: at most the driver's tier 1.0, no RT cores), AMD RX 5000 and older (RX 400/500, Vega, Radeon VII,
        // R5/R7/R9). What it lacks, or null for every other name (RTX, RX 6000+, Arc, and names it doesn't know).
        public static string NoRayTracing(string card)
        {
            if (string.IsNullOrEmpty(card)) return null;
            if (Regex.IsMatch(card, @"\bGeForce\s+(GTX?\s|MX\s?\d)", RegexOptions.IgnoreCase))
                return "no hardware ray tracing (GTX 16 series and older)";
            if (Regex.IsMatch(card, @"\bRadeon(\(TM\))?\s+(RX\s*(5\d{3}[A-Z]?|[45]\d{2}[A-Z]?)\b|RX\s*Vega|Vega\s+(56|64|Frontier)\b|VII\b|R[579]\s)", RegexOptions.IgnoreCase))
                return "no hardware ray tracing (RX 5000 series and older)";
            return null;
        }

        // NVIDIA's own way of saying its driver version (32.0.15.6614 -> 566.14); others as Windows says it.
        public static string DriverName(string card, string version)
        {
            if (string.IsNullOrEmpty(version)) return "";
            if (card != null && card.IndexOf("NVIDIA", StringComparison.OrdinalIgnoreCase) >= 0)
            {
                string[] p = version.Split('.');
                if (p.Length == 4)
                {
                    string digits = p[2] + p[3].PadLeft(4, '0');
                    if (digits.Length >= 5) { digits = digits.Substring(digits.Length - 5); return digits.Substring(0, 3) + "." + digits.Substring(3); }
                }
            }
            return version;
        }

        // The checks for what was read.
        public static List<Check> Judge(Facts f)
        {
            List<Check> all = JudgeRead(f);
            // A check whose part is still out says so ("Checking…"), one whose part did not come back in time "Couldn't
            // check"; neither counts as to fix.
            lock (f)
                foreach (Step st in f.Steps)
                {
                    bool late = f.Missed.Contains(st.Name), wait = f.Pending.Contains(st.Name);
                    if (!late && !wait) continue;
                    foreach (string name in st.Checks)
                    {
                        Check c = all.Find(x => x.Name == name);
                        if (c == null) { c = new Check { Name = name }; all.Add(c); }
                        if (c.Level == NotKnown && c.Value != null && c.Value.StartsWith("Couldn't", StringComparison.Ordinal)) continue;
                        c.Level = NotKnown; c.Fix = null; c.FixName = null;
                        c.Pending = wait && !late;
                        c.Value = late ? "Couldn't check: Windows did not answer within " + (StepMs / 1000) + " seconds (" + st.Name + ")." : "Checking…";
                        c.Why = late ? "The PC was too busy to answer in time. Check again when it is quieter." : null;
                    }
                }
            return all;
        }

        static List<Check> JudgeRead(Facts f)
        {
            List<Check> all = new List<Check>();
            Func<string, string, string, string, Check> add = delegate(string name, string value, string level, string why)
            {
                Check c = new Check { Name = name, Value = value, Level = level, Why = why };
                all.Add(c);
                return c;
            };

            // The graphics driver.
            if (f.Card == null) add("Graphics driver", "No graphics card found that Windows reports working.", Problem, "larp needs a DirectX 12 card with ray tracing and mesh shaders, with its driver installed.");
            else
            {
                string v = (f.Driver != null ? "Version " + DriverName(f.Card, f.Driver) + " for the " : "The driver of the ") + f.Card + (f.DriverDate > DateTime.MinValue ? ", from " + f.DriverDate.ToString("yyyy-MM-dd") : "") + ".";
                bool old = f.DriverDate > DateTime.MinValue && (f.Now - f.DriverDate).TotalDays > 365;
                add("Graphics driver", v, old ? Warning : Ok, old ? "The driver is over a year old: install the card maker's newest." : null);
                // A card without the ray tracing larp needs (DirectX ray tracing tier 1.1): larp leaves the game's ray-traced
                // passes out there, and the lighting built on them is missing, so the picture is white or black and very slow
                // (a GTX 1660 Ti report, 12-20). Said only for cards known to lack it; other cards get no line.
                string lacks = NoRayTracing(f.Card);
                if (lacks != null)
                    add("Graphics card", f.Card + ": " + lacks + ".", Problem,
                        "larp needs a card with ray tracing and mesh shaders: NVIDIA RTX 20 series or newer, AMD RX 6000 or newer, or Intel Arc. On this card the game's lighting is left out, so the picture comes out broken (white or black) and very slow.");
            }

            // The game's files.
            if (string.IsNullOrEmpty(f.GameExe)) add("Game files", "No game picked.", Problem, "Pick the game's .exe (game_scarlett_master.exe).").Fix = FixGame;
            else if (!File.Exists(f.GameExe)) add("Game files", "Not there any more: " + f.GameExe, Problem, "Pick the game's .exe again.").Fix = FixGame;
            else
            {
                string missing = Settings.MissingGameFiles(f.GameExe);
                Check c = add("Game files", missing.Length == 0 ? Path.GetDirectoryName(f.GameExe) : missing + " is missing beside " + Path.GetFileName(f.GameExe), missing.Length == 0 ? Ok : Problem,
                    missing.Length == 0 ? null : "The game is not fully copied, or this is not its folder.");
                if (missing.Length > 0) c.Fix = FixGame;
            }

            // Replacement shaders (bin\shader-replace): no package has them any more and larp does not read the folder.
            // Files there are an older version's, left by an update into the same folder.
            if (f.Larp != null && f.ShaderFiles > 0)
                add("Replacement shaders", f.ShaderFiles + " files of an older version in bin\\shader-replace.", Warning, "They are not used any more: delete the folder, or unzip the release into a new folder.");

            // The NVIDIA shader heap (Play checks it before every start).
            if (f.Card != null && MainForm.HeapCheck(f.Card))
            {
                bool unset = MainForm.HeapUnset(f.Heap), known = f.Heap == "set" || f.Heap == "none" || unset;
                Check c = add("NVIDIA shader heap", unset ? "Not set." : f.Heap == "set" ? "Set: the larger heap is in larp's driver profile." : f.Heap == "none" ? "Nothing to set (no NVIDIA driver settings)." : "Not checked yet (Play checks it).",
                    unset ? Warning : known ? Ok : NotKnown, unset || !known ? "At the driver's 512 MB default the game can crash (device removed)." : null);
                if (unset || !known) { c.Fix = FixHeap; c.FixName = "Set (admin)"; }
            }

            // Windows Developer Mode (fix/tester-14's notice, here as a check): without it the driver's background shader
            // work cannot be switched off.
            if (WinDevMode.Notice(f.WinDev))
            {
                Check c = add("Windows Developer Mode", "Off.", Warning, WinDevMode.Text);
                c.Fix = FixWinDev; c.FixName = "Turn on (admin)";
            }
            else if (f.WinDev == true) add("Windows Developer Mode", "On: the driver's background shader work is switched off in the game.", Ok, null);

            // The program Play starts (1.4): larp.exe, or larp-avx2.exe for processors with AVX2 (CpuLevel.cs).
            if (f.CpuBuild != null) add("CPU build", f.CpuBuild + ".", Ok, null);

            if (!f.Full) return all;

            // Hardware-accelerated GPU scheduling: frame generation needs it on.
            if (f.Hags == 1) { Check c = add("GPU scheduling", "Hardware-accelerated GPU scheduling is off.", Warning, "DLSS and FSR frame generation need it on; frames are paced better with it."); c.Fix = FixHags; c.FixName = "Turn on (admin)…"; }
            else add("GPU scheduling", f.Hags == 2 ? "Hardware-accelerated GPU scheduling is on." : "Windows' default (not set).", Ok, null);

            // Integrated graphics beside a card.
            List<string> chips = f.Present.FindAll(Integrated), cards = f.Present.FindAll(n => !Integrated(n));
            if (chips.Count > 0 && cards.Count > 0)
            {
                bool set = f.GpuPreference != null && f.GpuPreference.Contains("GpuPreference=2;");
                Check c = add("Graphics for larp", set ? "Windows runs larp.exe and larp-avx2.exe on the " + cards[0] + " (high performance)." : "Windows decides which of the two graphics larp.exe and larp-avx2.exe run on (" + chips[0] + " is on beside the card).",
                    set ? Ok : Warning, set ? null : "Setting it to high performance makes sure it is the card.");
                if (!set) { c.Fix = FixGpu; c.FixName = "High performance"; }
            }
            else if (chips.Count > 0) add("Graphics for larp", "Only " + chips[0] + " found.", Warning, "larp needs a DirectX 12 card with ray tracing and mesh shaders; graphics built into the processor run it slowly, if at all.");
            else add("Graphics for larp", "One graphics card: larp.exe runs on it.", Ok, null);

            // RAM: 16 GB at least, 32 GB recommended (README).
            if (f.RamGb > 0)
                add("RAM", string.Format("{0:0} GB.", Math.Ceiling(f.RamGb)), f.RamGb < 15 ? Problem : f.RamGb < 28 ? Warning : Ok,
                    f.RamGb < 28 ? "larp's working set is 15 to 17 GB: 32 GB is recommended. Close other programs (browsers too) while you play." : null);

            // The page file: RAM and page file together must hold what the game commits (about 22 GB, more while shaders
            // are made); Windows refused memory at that limit (ISSUES.md, "memory allocation of N bytes failed").
            if (f.PageAuto == true) add("Page file", string.Format("Managed by Windows (RAM and page file now {0:0} GB).", f.CommitGb), Ok, null);
            else
            {
                double page = Math.Max(0, f.CommitGb - f.RamGb);
                bool none = page < 0.5, small = f.CommitGb > 0 && f.CommitGb < 40;
                Check c = add("Page file", none ? "No page file." : string.Format("{0:0} GB (RAM and page file {1:0} GB).", page, f.CommitGb), none ? Problem : small ? Warning : Ok,
                    none || small ? "The game and its shader work commit over 22 GB; at the limit Windows refuses memory and the game closes." : null);
                if (none || small) { c.Fix = FixPageFile; c.FixName = "Let Windows manage (admin)…"; }
            }

            // Free disk: the cache's drive, the package's and Windows' (the page file's).
            List<string> low = new List<string>(), each = new List<string>();
            bool lowest = false, cacheLow = false;
            foreach (KeyValuePair<string, double> d in f.Free)
            {
                each.Add(string.Format("{0} {1:0} GB", d.Key, d.Value));
                if (d.Value < 20) { low.Add(d.Key); if (f.CacheDir != null && f.CacheDir.StartsWith(d.Key, StringComparison.OrdinalIgnoreCase)) cacheLow = true; }
                if (d.Value < 5) lowest = true;
            }
            Check disk = add("Free disk", each.Count == 0 ? "Not known." : string.Join(", ", each.ToArray()) + " free.", low.Count == 0 ? Ok : lowest ? Problem : Warning,
                low.Count == 0 ? null : "Under 20 GB free on " + string.Join(", ", low.ToArray()) + ": the shader cache, the page file and Windows need room; a full drive stops the game.");
            if (cacheLow) { disk.Fix = FixClean; disk.FixName = "Clean old cache"; }

            // Overlays.
            string seen = (f.Overlays.Count == 0 ? "" : string.Join(", ", f.Overlays.ToArray()) + " running.")
                + (f.Hooked.Count == 0 ? "" : (f.Overlays.Count == 0 ? "" : " ") + "In the last run's game" + (f.HookedRun.Length > 0 ? " (" + f.HookedRun + ")" : "") + ": " + string.Join(", ", f.Hooked.ToArray()) + ".");
            bool anyOverlay = f.Overlays.Count + f.Hooked.Count > 0;
            add("Overlays", anyOverlay ? seen : "None of the known ones running or in the last run's game.", anyOverlay ? Warning : Ok,
                anyOverlay ? "Overlays that hook into games can make larp stutter or crash: close them, or turn their in-game overlay off." : null);

            // Controller remappers: larp reads the controllers itself, so a remapper's own virtual controller beside the
            // real one doubles every press (or its keys take the pad's place). Steam alone is no warning: its Steam Input
            // touches only the controllers it is set to manage, so the OK line says what to do if presses come twice.
            add("Controller remappers", f.Remappers.Count > 0 ? string.Join(", ", f.Remappers.ToArray()) + " running."
                    : "None of the known ones running." + (f.Steam ? " Steam is: if a controller's presses come twice, turn Steam Input off for it (Steam > Settings > Controller)." : ""),
                f.Remappers.Count == 0 ? Ok : Warning,
                f.Remappers.Count == 0 ? null : "larp reads controllers itself: a remapper's extra virtual controller makes presses count twice or go missing. Close it, or turn its controller emulation off, while you play.");

            // A card with little memory (the small-card suggestion, 1.4: here, never asked at the start).
            if (f.Card != null && f.CardGb >= SmallCardGb) add("Card memory", string.Format("{0:0} GB.", f.CardGb), Ok, null);
            if (f.Card != null && f.CardGb > 0 && f.CardGb < SmallCardGb)
            {
                Check c = add("Card memory", string.Format("{0:0} GB on the card.", f.CardGb), Warning,
                    "On cards under 9.5 GB (8 GB and less) the memory can fill within minutes and the frame rate drops; texture detail 2 levels down and frame generation off use much less of it.");
                c.Fix = FixMemory; c.FixName = "Use lighter settings…";
            }

            // Texture detail for the card (1.4, owner 12-12): a recommendation only, never set by itself; its button opens
            // the row. Every console-defaults preset leaves textures full.
            string want = f.Card == null ? null : TextureAdvice(f.CardGb);
            if (want != null)
            {
                int have = Math.Max(0, Array.IndexOf(TextureLevels, f.Textures ?? TextureLevels[0]));
                if (have >= Array.IndexOf(TextureLevels, want))
                    add("Texture detail", string.Format("{0}, as recommended for this card ({1:0} GB).", Cap(TextureLevels[have]), f.CardGb), Ok, null);
                else
                {
                    Check t = add("Texture detail", string.Format("{0}; {1} is recommended for this card ({2:0} GB).", Cap(TextureLevels[have]), want, f.CardGb), Warning,
                        "Lower texture detail leaves the card's memory room, so the frame rate does not drop once it fills. Each level down takes about three quarters off the nearest textures' memory. Nothing is changed unless you change it.");
                    t.Fix = FixTextures; t.FixName = "Show Texture detail";
                }
            }
            return all;
        }

        // The Texture detail row's values, from the game's own down.
        public static readonly string[] TextureLevels = { "full", "1 level down", "2 levels down" };

        // A card with less memory than this (GB) is a small card: the Card memory line and its fix, and the Texture
        // detail line, use it alike (1.4 review: they disagreed, 2 levels down against 1).
        public const double SmallCardGb = 9.5;

        // The Texture detail a card with `gb` of its own memory is recommended: 2 levels down under SmallCardGb, as the
        // Card memory fix sets (owner 12-12); null: full is fine, or not known.
        public static string TextureAdvice(double gb)
        {
            if (gb <= 0) return null;
            return gb < SmallCardGb ? TextureLevels[2] : null;
        }

        // Play's System dot: grey before any check, Dim while a part is still being read (1.4 review: it was orange
        // then), green for all good, orange for something to fix.
        public static Color Dot(List<Check> checks)
        {
            if (checks == null) return Theme.Faint;
            if (checks.Exists(c => c.Pending)) return Theme.Dim;
            return Summary(checks) == "All good" ? Theme.Good : Theme.Warn;
        }

        // The line at the top: "All good", or "N to fix".
        public static string Summary(List<Check> checks)
        {
            int n = checks.FindAll(c => c.Level == Warning || c.Level == Problem).Count;
            if (checks.Exists(c => c.Pending)) return n == 0 ? "checking…" : n + " to fix so far, checking…";
            return n == 0 ? "All good" : n + " to fix";
        }

        // ---- reading this PC ----

        [StructLayout(LayoutKind.Sequential)]
        class MemoryStatus { public uint Length = 64, Load; public ulong Total, Avail, PageTotal, PageAvail, VirtualTotal, VirtualAvail, Extended; }
        [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx([In, Out] MemoryStatus m);

        // What this PC has, for the checks (off the window's thread: WMI and the processes take a moment).
        public static Facts Read(Store s, string larp, string cacheDir, bool full) { return Read(s, larp, cacheDir, full, null); }

        // Each part read on its own thread at once, at most StepMs each (1.4 test, owner 12-12: a busy PC took over 2
        // minutes, one WMI query waiting on the next): a part not back by then is "Couldn't check" (Missed) and the rest
        // is judged without it. `arrived` (null: none) is told after each part, from that part's thread, so the tab can
        // show what is in while the rest is read; the parts still out are in Pending. Each part's time goes into Took
        // and one launcher.log line.
        public static Facts Read(Store s, string larp, string cacheDir, bool full, Action<Facts> arrived)
        {
            Facts f = new Facts { Full = full, Larp = larp, GameExe = s.Get("game_exe", ""), Heap = s.Get("heap", ""), CacheDir = cacheDir, Textures = s.Get("textures", "full") };
            f.RamGb = Machine.RamGB();
            List<Step> steps = Steps(s, larp, cacheDir, full);
            Run(steps, f, StepMs, arrived);
            List<string> took = new List<string>();
            lock (f) foreach (Step st in steps) took.Add(st.Name + " " + (f.Missed.Contains(st.Name) ? "over " + StepMs + " ms (couldn't check)" : f.Took[st.Name] + " ms"));
            Store.Note("system checks: " + string.Join(", ", took.ToArray()));
            return f;
        }

        // How long one part of the checks may take (ms).
        public static int StepMs = 8000;

        // One part of what the checks read: its name (in the log), what it reads into the facts (each part sets its own
        // fields, each at once, so a part that comes back late changes nothing half-way), and the checks that need it.
        public class Step { public string Name; public Action<Facts> Read; public string[] Checks; }

        static List<Step> Steps(Store s, string larp, string cacheDir, bool full)
        {
            List<Step> l = new List<Step>();
            l.Add(new Step { Name = "card", Checks = new string[] { "Graphics driver", "Card memory", "Texture detail" }, Read = delegate(Facts f) { double gb; string card = Machine.Card(out gb); f.CardGb = gb; f.Card = card; } });
            l.Add(new Step { Name = "driver", Checks = new string[] { "Graphics driver", "Graphics for larp" }, Read = delegate(Facts f)
            {
                List<string> present = new List<string>();
                string driver = null;
                DateTime date = DateTime.MinValue;
                double gb;
                string card = Machine.Card(out gb);
                using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT Name, DriverVersion, DriverDate, ConfigManagerErrorCode FROM Win32_VideoController"))
                    foreach (System.Management.ManagementBaseObject o in q.Get())
                    {
                        object err = o["ConfigManagerErrorCode"];
                        if (err != null && Convert.ToInt32(err) != 0) continue;
                        string name = (o["Name"] ?? "").ToString().Trim();
                        present.Add(name);
                        if (card != null && name.Equals(card.Trim(), StringComparison.OrdinalIgnoreCase))
                        {
                            driver = (o["DriverVersion"] ?? "").ToString();
                            string d = (o["DriverDate"] ?? "").ToString();
                            DateTime when;
                            if (d.Length >= 8 && DateTime.TryParseExact(d.Substring(0, 8), "yyyyMMdd", CultureInfo.InvariantCulture, DateTimeStyles.None, out when)) date = when;
                        }
                    }
                f.Driver = driver; f.DriverDate = date; f.Present = present;
            } });
            l.Add(new Step { Name = "developer mode", Checks = new string[] { "Windows Developer Mode" }, Read = delegate(Facts f) { f.WinDev = WinDevMode.On(); } });
            if (larp != null)
                l.Add(new Step { Name = "cpu build", Checks = new string[] { "CPU build", "Replacement shaders" }, Read = delegate(Facts f)
                {
                    string sr = Path.Combine(Path.GetDirectoryName(larp), "shader-replace");
                    int files;
                    try { files = Directory.Exists(sr) ? Directory.GetFiles(sr).Length : -1; } catch (Exception) { files = -1; }
                    f.ShaderFiles = files;
                    f.CpuBuild = CpuLevel.Choose(s, larp).Line;
                } });
            if (!full) return l;
            l.Add(new Step { Name = "gpu scheduling", Checks = new string[] { "GPU scheduling" }, Read = delegate(Facts f)
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"))
                {
                    object v = k == null ? null : k.GetValue("HwSchMode");
                    if (v is int) f.Hags = (int)v;
                }
            } });
            l.Add(new Step { Name = "graphics preference", Checks = new string[] { "Graphics for larp" }, Read = delegate(Facts f)
            {
                // Set only when every CPU build has it (larp.exe and larp-avx2.exe: Play starts either).
                string pref = null;
                foreach (string exe in CpuLevel.Programs(larp))
                {
                    pref = GpuPreference(exe);
                    if (pref == null || !pref.Contains("GpuPreference=2;")) break;
                }
                f.GpuPreference = pref;
            } });
            l.Add(new Step { Name = "page file", Checks = new string[] { "Page file" }, Read = delegate(Facts f)
            {
                MemoryStatus m = new MemoryStatus();
                double commit = GlobalMemoryStatusEx(m) ? m.PageTotal / 1073741824.0 : 0;
                bool? auto = null;
                using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT AutomaticManagedPagefile FROM Win32_ComputerSystem"))
                    foreach (System.Management.ManagementBaseObject o in q.Get())
                        if (o["AutomaticManagedPagefile"] is bool) auto = (bool)o["AutomaticManagedPagefile"];
                f.CommitGb = commit; f.PageAuto = auto;
            } });
            l.Add(new Step { Name = "free disk", Checks = new string[] { "Free disk" }, Read = delegate(Facts f)
            {
                List<string> drives = new List<string>();
                foreach (string p in new string[] { cacheDir, larp, Environment.GetFolderPath(Environment.SpecialFolder.Windows) })
                {
                    if (string.IsNullOrEmpty(p)) continue;
                    string root = Path.GetPathRoot(Path.GetFullPath(p)).TrimEnd('\\');
                    if (root.Length > 0 && !drives.Exists(d => d.Equals(root, StringComparison.OrdinalIgnoreCase))) drives.Add(root);
                }
                List<KeyValuePair<string, double>> free = new List<KeyValuePair<string, double>>();
                foreach (string d in drives)
                {
                    try { free.Add(new KeyValuePair<string, double>(d, new DriveInfo(d).AvailableFreeSpace / 1073741824.0)); }
                    catch (Exception) { }
                }
                f.Free = free;
            } });
            l.Add(new Step { Name = "programs running", Checks = new string[] { "Overlays", "Controller remappers" }, Read = delegate(Facts f)
            {
                List<string> names = new List<string>();
                foreach (Process p in Process.GetProcesses()) { try { names.Add(p.ProcessName); } catch (Exception) { } finally { p.Dispose(); } }
                f.Remappers = RemappersIn(names);
                f.Steam = names.Exists(n => n.Equals("steam", StringComparison.OrdinalIgnoreCase));
                f.Overlays = OverlaysIn(names);
            } });
            l.Add(new Step { Name = "last run's log", Checks = new string[] { "Overlays" }, Read = delegate(Facts f) { string log = MainForm.NewestLogIn(Store.LogDir); f.Hooked = Hooked(log); f.HookedRun = RunTime(log); } });
            return l;
        }

        // `steps` read at once into `f`, each on its own thread, waiting at most `ms` for each from the start; a part not
        // back is in f.Missed, one that failed counts as read (its facts stay unknown, as before).
        public static void Run(List<Step> steps, Facts f, int ms, Action<Facts> arrived)
        {
            lock (f) { f.Steps = steps; foreach (Step st in steps) f.Pending.Add(st.Name); }
            List<System.Threading.Thread> threads = new List<System.Threading.Thread>();
            foreach (Step step in steps)
            {
                Step st = step;
                System.Threading.Thread th = new System.Threading.Thread(delegate()
                {
                    Stopwatch w = Stopwatch.StartNew();
                    try { st.Read(f); }
                    catch (Exception) { }
                    lock (f)
                    {
                        if (f.Missed.Contains(st.Name)) return;   // too late: its facts were judged without it
                        f.Pending.Remove(st.Name);
                        f.Took[st.Name] = w.ElapsedMilliseconds;
                    }
                    if (arrived != null) try { arrived(f); } catch (Exception) { }
                });
                th.IsBackground = true;
                th.Name = "system check: " + st.Name;
                threads.Add(th);
                th.Start();
            }
            DateTime end = DateTime.UtcNow.AddMilliseconds(ms);
            foreach (System.Threading.Thread th in threads) th.Join(TimeSpan.FromMilliseconds(Math.Max(0, (end - DateTime.UtcNow).TotalMilliseconds)));
            lock (f) foreach (Step st in steps) if (f.Pending.Remove(st.Name)) f.Missed.Add(st.Name);
        }

        // ---- the fixes that need no administrator rights ----

        const string GpuKey = @"Software\Microsoft\DirectX\UserGpuPreferences";

        // Windows' graphics setting for `exe` (Settings > System > Display > Graphics), null: none.
        public static string GpuPreference(string exe)
        {
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(GpuKey))
                    return k == null ? null : k.GetValue(exe) as string;
            }
            catch (Exception) { return null; }
        }

        // larp.exe on the card, not the integrated chip: Windows' own graphics setting for it, "High performance" (the
        // current user's; no administrator rights), and for larp-avx2.exe beside it (1.4) when it is there; the check is OK only when both have it. Undo:
        // Windows' Settings > System > Display > Graphics.
        public static void UseCard(string larp)
        {
            using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.CurrentUser.CreateSubKey(GpuKey))
                foreach (string exe in CpuLevel.Programs(larp)) k.SetValue(exe, "GpuPreference=2;", Microsoft.Win32.RegistryValueKind.String);
        }

        // ---- the fixes that need them: the launcher started again as administrator with --fix <name> ----

        // Run by Program.Main as administrator: 0 done, 1 failed.
        public static int Elevated(string names)
        {
            int code = 0;
            foreach (string name in names.Split(',')) if (Elevated1(name.Trim()) != 0) code = 1;
            return code;
        }

        static int Elevated1(string name)
        {
            try
            {
                if (name == FixHags)
                {
                    using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.CreateSubKey(@"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"))
                        k.SetValue("HwSchMode", 2, Microsoft.Win32.RegistryValueKind.DWord);
                    return 0;
                }
                if (name == FixPageFile)
                {
                    using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT * FROM Win32_ComputerSystem"))
                        foreach (System.Management.ManagementObject o in q.Get())
                        {
                            o["AutomaticManagedPagefile"] = true;
                            o.Put();
                        }
                    return 0;
                }
            }
            catch (Exception) { }
            return 1;
        }
    }
}
