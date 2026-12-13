// The System tab's checks (1.4): "All good" or "N to fix" at the top, an OK / Warning / Problem tag on each. Always:
// the graphics driver, the game's files, the replacement shaders and (NVIDIA) the shader heap. Check this PC adds what
// makes the game slow or crash: hardware-accelerated GPU scheduling, integrated graphics, the page file, free disk,
// overlays that hook into games, and a card with little memory. A check with a fix names it; every fix says what it
// changes and asks first; administrator rights only where Windows needs them (HAGS, the page file, the NVIDIA profile).
// What is read (Facts) and what is judged (Judge) are apart, so the rules are tested without this PC.
using System;
using System.Collections.Generic;
using System.Diagnostics;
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
        public class Check { public string Name, Value, Level, Why, Fix, FixName; }

        public const string FixWinDev = "windev", FixGame = "game", FixHeap = "heap", FixHags = "hags", FixGpu = "gpu", FixPageFile = "pagefile", FixClean = "clean", FixMemory = "memory";

        // What the checks read of this PC. Full: Check this PC's too.
        public class Facts
        {
            public bool Full;
            public string Card, Driver, Larp, GameExe, ShaderReplace, Heap, CacheDir;
            public DateTime DriverDate;
            public double CardGb, RamGb, CommitGb;
            public int ShaderFiles = -1;   // -1: no folder
            public int? Hags;              // HwSchMode: 2 on, 1 off, null not set
            public bool? WinDev;           // Windows Developer Mode (WinDevMode.On; null: not known)
            public bool? PageAuto;         // Windows manages the page file's size
            public List<string> Present = new List<string>();
            public string GpuPreference;   // Windows' graphics setting for the program Play starts ("GpuPreference=2;"), null none
            public string CpuBuild;        // the program Play starts and why (CpuLevel.Choice.Line), null: no larp.exe
            public List<KeyValuePair<string, double>> Free = new List<KeyValuePair<string, double>>();   // drive, GB free
            public List<string> Overlays = new List<string>();
            public DateTime Now = DateTime.Now;
        }

        // Overlays and recorders that hook into every game's frames, by their process names.
        static readonly string[,] Hooks = {
            { "RTSS", "RivaTuner Statistics Server" }, { "RTSSHooksLoader64", "RivaTuner Statistics Server" }, { "MSIAfterburner", "MSI Afterburner" },
            { "Overwolf", "Overwolf" }, { "NVIDIA Overlay", "NVIDIA overlay" }, { "NVIDIA Share", "NVIDIA overlay" }, { "Discord", "Discord (its in-game overlay)" },
            { "medal", "Medal" }, { "GameBar", "Xbox Game Bar" }, { "obs64", "OBS (game capture)" }, { "FPSMonitor", "FPS Monitor" }, { "Bandicam", "Bandicam" } };

        // The overlays among running processes `names` (each once, in Hooks' order).
        public static List<string> OverlaysIn(IEnumerable<string> names)
        {
            List<string> found = new List<string>();
            HashSet<string> running = new HashSet<string>(names, StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < Hooks.GetLength(0); i++)
                if (running.Contains(Hooks[i, 0]) && !found.Contains(Hooks[i, 1])) found.Add(Hooks[i, 1]);
            return found;
        }

        // An integrated graphics chip, by its name: Intel's other than Arc, and AMD's Radeon Graphics / Vega in a processor.
        public static bool Integrated(string name)
        {
            if (name == null) return false;
            if (name.IndexOf("Intel", StringComparison.OrdinalIgnoreCase) >= 0) return name.IndexOf("Arc", StringComparison.OrdinalIgnoreCase) < 0;
            return Regex.IsMatch(name, @"Radeon\(TM\) Graphics|Radeon Graphics|Vega \d+ Graphics|Radeon \d{3}M\b", RegexOptions.IgnoreCase);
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

            // The replacement shaders (bin\shader-replace, which larp needs to start).
            if (f.Larp != null)
            {
                if (f.ShaderFiles < 0) add("Replacement shaders", "No shader-replace folder beside larp.exe.", Problem, "larp stops at its start without it: unzip the release again into a new folder.");
                else if (f.ShaderFiles == 0) add("Replacement shaders", "The folder is empty.", Warning, "The translator's own shaders run instead of larp's replacements (some pictures differ).");
                else add("Replacement shaders", f.ShaderFiles + " files.", Ok, null);
            }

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

            // The program Play starts (1.4): larp.exe, or larp-v3.exe for processors with AVX2 (CpuLevel.cs).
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
                Check c = add("Graphics for larp", set ? "Windows runs larp.exe on the " + cards[0] + " (high performance)." : "Windows decides which of the two graphics larp.exe runs on (" + chips[0] + " is on beside the card).",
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
            add("Overlays", f.Overlays.Count == 0 ? "None of the known ones running." : string.Join(", ", f.Overlays.ToArray()) + " running.", f.Overlays.Count == 0 ? Ok : Warning,
                f.Overlays.Count == 0 ? null : "Overlays that hook into games can make larp stutter or crash: close them, or turn their in-game overlay off.");

            // A card with little memory (the small-card suggestion, 1.4: here, never asked at the start).
            if (f.Card != null && f.CardGb >= 9.5) add("Card memory", string.Format("{0:0} GB.", f.CardGb), Ok, null);
            if (f.Card != null && f.CardGb > 0 && f.CardGb < 9.5)
            {
                Check c = add("Card memory", string.Format("{0:0} GB on the card.", f.CardGb), Warning,
                    "On cards with 8 GB or less the memory can fill within minutes and the frame rate drops; texture detail 2 levels down and frame generation off use much less of it.");
                c.Fix = FixMemory; c.FixName = "Use lighter settings…";
            }
            return all;
        }

        // The line at the top: "All good", or "N to fix".
        public static string Summary(List<Check> checks)
        {
            int n = checks.FindAll(c => c.Level == Warning || c.Level == Problem).Count;
            return n == 0 ? "All good" : n + " to fix";
        }

        // ---- reading this PC ----

        [StructLayout(LayoutKind.Sequential)]
        class MemoryStatus { public uint Length = 64, Load; public ulong Total, Avail, PageTotal, PageAvail, VirtualTotal, VirtualAvail, Extended; }
        [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx([In, Out] MemoryStatus m);

        // What this PC has, for the checks (off the window's thread: WMI and the processes take a moment).
        public static Facts Read(Store s, string larp, string cacheDir, bool full)
        {
            Facts f = new Facts { Full = full, Larp = larp, GameExe = s.Get("game_exe", ""), Heap = s.Get("heap", ""), CacheDir = cacheDir };
            f.Card = Machine.Card(out f.CardGb);
            f.WinDev = WinDevMode.On();
            f.RamGb = Machine.RamGB();
            string runs = larp;
            if (larp != null)
            {
                CpuLevel.Choice cpu = CpuLevel.Choose(s, larp);
                f.CpuBuild = cpu.Line;
                runs = cpu.Exe;
                string sr = Path.Combine(Path.GetDirectoryName(larp), "shader-replace");
                try { f.ShaderFiles = Directory.Exists(sr) ? Directory.GetFiles(sr).Length : -1; } catch (Exception) { f.ShaderFiles = -1; }
            }
            try
            {
                using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT Name, DriverVersion, DriverDate, ConfigManagerErrorCode FROM Win32_VideoController"))
                    foreach (System.Management.ManagementBaseObject o in q.Get())
                    {
                        object err = o["ConfigManagerErrorCode"];
                        if (err != null && Convert.ToInt32(err) != 0) continue;
                        string name = (o["Name"] ?? "").ToString().Trim();
                        f.Present.Add(name);
                        if (f.Card != null && name.Equals(f.Card.Trim(), StringComparison.OrdinalIgnoreCase))
                        {
                            f.Driver = (o["DriverVersion"] ?? "").ToString();
                            string date = (o["DriverDate"] ?? "").ToString();
                            DateTime d;
                            if (date.Length >= 8 && DateTime.TryParseExact(date.Substring(0, 8), "yyyyMMdd", CultureInfo.InvariantCulture, DateTimeStyles.None, out d)) f.DriverDate = d;
                        }
                    }
            }
            catch (Exception) { }
            if (!full) return f;
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"))
                {
                    object v = k == null ? null : k.GetValue("HwSchMode");
                    if (v is int) f.Hags = (int)v;
                }
            }
            catch (Exception) { }
            if (runs != null) f.GpuPreference = GpuPreference(runs);
            MemoryStatus m = new MemoryStatus();
            if (GlobalMemoryStatusEx(m)) f.CommitGb = m.PageTotal / 1073741824.0;
            try
            {
                using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT AutomaticManagedPagefile FROM Win32_ComputerSystem"))
                    foreach (System.Management.ManagementBaseObject o in q.Get())
                        if (o["AutomaticManagedPagefile"] is bool) f.PageAuto = (bool)o["AutomaticManagedPagefile"];
            }
            catch (Exception) { }
            List<string> drives = new List<string>();
            foreach (string p in new string[] { cacheDir, larp, Environment.GetFolderPath(Environment.SpecialFolder.Windows) })
            {
                if (string.IsNullOrEmpty(p)) continue;
                string root = Path.GetPathRoot(Path.GetFullPath(p)).TrimEnd('\\');
                if (root.Length > 0 && !drives.Exists(d => d.Equals(root, StringComparison.OrdinalIgnoreCase))) drives.Add(root);
            }
            foreach (string d in drives)
            {
                try { f.Free.Add(new KeyValuePair<string, double>(d, new DriveInfo(d).AvailableFreeSpace / 1073741824.0)); }
                catch (Exception) { }
            }
            List<string> names = new List<string>();
            foreach (Process p in Process.GetProcesses()) { try { names.Add(p.ProcessName); } catch (Exception) { } finally { p.Dispose(); } }
            f.Overlays = OverlaysIn(names);
            return f;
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
        // current user's; no administrator rights), and for larp-v3.exe beside it (1.4) when it is there. Undo:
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
