// The larp launcher: a window with Play, System, Settings, Add-ons, Saves and Console, picked in its sidebar (Shell.cs
// and the Page*.cs files since 1.4). Play starts
// `larp.exe run "<game.exe>" --execute -- -skipToIIS` and writes larp's output to a log file. A setting the
// game's F10 menu also has is kept in the game's settings.ini, which both change (GameIni); the others are
// given as LARP_* variables (Settings.Options says which row goes where). The look and most of the code are DILIH's launcher's
// (DropItLikeItsHot, launcher\Launcher.cs; Ui.cs here); the settings are larp's own
// (crates\larp-game\src\settings.rs, crates\larp-core\src\config.rs and the variables the layer reads).
//
// larp.exe is looked for beside this program or in a bin folder beside it. With larp.exe in a folder
// named bin (the package's layout) the game runs in the folder above it, with cache\ and data\ there
// by default, as the package's own scripts do.
//
// Built by scripts\build-launcher.ps1 with the C# compiler of the .NET Framework that every
// Windows 10/11 has (C# 5: no newer syntax here).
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

[assembly: AssemblyTitle("dilih-stable launcher")]
[assembly: AssemblyProduct("dilih-stable")]
[assembly: AssemblyDescription("Settings and start for larp")]
[assembly: AssemblyCopyright("GPL-3.0-or-later")]
[assembly: AssemblyVersion("1.5.0.0")]
[assembly: AssemblyFileVersion("1.5.0.0")]
// The release's label as players read it (the Play page, F10's header through larp.exe, the package's name and
// BUILD.txt): the version and, for a playtest, its RC. scripts\package-testers.ps1 reads it and builds it into larp.exe.
[assembly: AssemblyInformationalVersion("1.5 RC8")]

namespace Larp
{
    static class Native
    {
        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    }

    // The main display's modes (EnumDisplaySettings), for the Resolution list.
    static class Display
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct DevMode
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
            public short SpecVersion, DriverVersion, Size, DriverExtra;
            public int Fields, PositionX, PositionY, Orientation, FixedOutput;
            public short Color, Duplex, YResolution, TTOption, Collate;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
            public short LogPixels;
            public int BitsPerPel, PelsWidth, PelsHeight, Flags, Frequency, IcmMethod, IcmIntent, MediaType, DitherType, Reserved1, Reserved2, PanningWidth, PanningHeight;
        }
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string device, int mode, ref DevMode m);

        // Every mode's size, "WxH", as Windows lists them (repeats included).
        public static List<string> Modes()
        {
            List<string> sizes = new List<string>();
            DevMode m = new DevMode();
            m.Size = (short)Marshal.SizeOf(typeof(DevMode));
            for (int n = 0; n < 1000 && EnumDisplaySettings(null, n, ref m); n++) sizes.Add(m.PelsWidth + "x" + m.PelsHeight);
            return sizes;
        }

        // A display's refresh rate now (ENUM_CURRENT_SETTINGS), 0 when Windows does not say.
        public static int Hz(string device)
        {
            DevMode m = new DevMode();
            m.Size = (short)Marshal.SizeOf(typeof(DevMode));
            return EnumDisplaySettings(device, -1, ref m) ? m.Frequency : 0;
        }
    }

    // What the PC has, for the low-RAM / small-card warning, the System page and the frame generation notes.
    static class Machine
    {
        // The card is looked up once a session (1.4): the registry and WMI took long enough that every changed setting
        // lagged (Push asked again each time).
        static bool looked;
        static string card;
        static double cardGb;
        [StructLayout(LayoutKind.Sequential)]
        class MemoryStatus { public uint Length = 64, Load; public ulong Total, Avail, PageTotal, PageAvail, VirtualTotal, VirtualAvail, Extended; }
        [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx([In, Out] MemoryStatus m);

        // Installed RAM as Windows counts it, in GB (0: not told).
        public static double RamGB()
        {
            MemoryStatus m = new MemoryStatus();
            return GlobalMemoryStatusEx(m) ? m.Total / 1073741824.0 : 0;
        }

        // The card larp will run on: its name and GB of its own memory (null: none found). The driver registry key
        // lists disabled and no longer present cards too, so only the ones Windows reports present and working count
        // (a laptop with an Intel Arc and a docked RTX showed "RTX cards only" and was held on FSR, 1.2.4); an NVIDIA
        // RTX among them comes first, else the most memory. No present list (WMI failed): every key, as before.
        public static string Card(out double gb)
        {
            lock (typeof(Machine))
            {
                if (!looked) { card = LookUp(out cardGb); looked = true; }
                gb = cardGb;
                return card;
            }
        }

        // The cards' names, for the System page's integrated-graphics check: those Windows reports present and working.
        public static List<string> Present() { return PresentCards(); }

        static string LookUp(out double gb)
        {
            List<KeyValuePair<string, double>> keys = new List<KeyValuePair<string, double>>();
            try
            {
                using (Microsoft.Win32.RegistryKey cls = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
                    foreach (string sub in cls == null ? new string[0] : cls.GetSubKeyNames())
                    {
                        Microsoft.Win32.RegistryKey k;
                        try { k = cls.OpenSubKey(sub); } catch (System.Security.SecurityException) { continue; }
                        if (k == null) continue;
                        using (k)
                        {
                            object q = k.GetValue("HardwareInformation.qwMemorySize"), d = k.GetValue("HardwareInformation.MemorySize");
                            double bytes = q is long ? (long)q : d is int ? (uint)(int)d : d is byte[] && ((byte[])d).Length >= 4 ? BitConverter.ToUInt32((byte[])d, 0) : 0;
                            string desc = (k.GetValue("DriverDesc") ?? "").ToString();
                            if (desc.Length > 0) keys.Add(new KeyValuePair<string, double>(desc, bytes / 1073741824.0));
                        }
                    }
            }
            catch (Exception) { }
            return PickCard(keys, PresentCards(), out gb);
        }

        // The display adapters Windows reports present and working (WMI Win32_VideoController, error code 0); empty
        // when WMI cannot be asked.
        static List<string> PresentCards()
        {
            List<string> names = new List<string>();
            try
            {
                using (System.Management.ManagementObjectSearcher s = new System.Management.ManagementObjectSearcher("SELECT Name, ConfigManagerErrorCode FROM Win32_VideoController"))
                    foreach (System.Management.ManagementBaseObject o in s.Get())
                    {
                        object err = o["ConfigManagerErrorCode"];
                        if (err != null && Convert.ToInt32(err) != 0) continue;
                        string n = (o["Name"] ?? "").ToString().Trim();
                        if (n.Length > 0) names.Add(n);
                    }
            }
            catch (Exception) { }
            return names;
        }

        // Of the registry's cards (name, GB) the one larp runs on: only those in present (when present is not empty),
        // an NVIDIA RTX first, then the most memory.
        public static string PickCard(List<KeyValuePair<string, double>> keys, List<string> present, out double gb)
        {
            gb = 0;
            string name = null;
            bool rtx = false;
            foreach (KeyValuePair<string, double> k in keys)
            {
                if (present.Count > 0 && !present.Exists(p => string.Equals(p, k.Key.Trim(), StringComparison.OrdinalIgnoreCase))) continue;
                bool isRtx = k.Key.IndexOf("NVIDIA", StringComparison.OrdinalIgnoreCase) >= 0 && k.Key.IndexOf("RTX", StringComparison.OrdinalIgnoreCase) >= 0;
                if (name == null || isRtx && !rtx || isRtx == rtx && k.Value > gb) { name = k.Key; gb = k.Value; rtx = isRtx; }
            }
            return name;
        }

        // A plain warning when the PC has less than larp needs to run well ("" when it has enough). Measured on the
        // pans at the bench house (feat/larp-lowend, 2026-12-05, 1440p DLSS Quality): larp's working set 15-17 GB (22 GB
        // committed), 9.2-9.5 GB of the card's own memory in use.
        public static string Warning()
        {
            double ram = RamGB(), vram;
            string card = Card(out vram);
            List<string> low = new List<string>();
            if (ram > 0 && ram < 20) low.Add(string.Format("{0:0} GB of RAM", ram));
            if (card != null && vram > 0 && vram < 10) low.Add(string.Format("a {0:0} GB card", vram));
            if (low.Count == 0) return "";
            return "This PC has " + string.Join(" and ", low.ToArray()) + ": less than larp needs to run smoothly. The System tab says what helps; close other programs (browsers too) while you play.";
        }
    }

    // Settings for this PC, set by themselves (DILIH's launcher, 3ad4fec76 and d8464af6e; its recommended-settings
    // rules, eca53c52e and 4caeda24b, for larp's lists): at the first start and whenever the card, the monitor, the
    // RAM or the processor changed. Only settings nobody chose are set: never set, or still the value set here
    // (kept in "auto_values"); what the player picked in the lists stays, also on new hardware. Never 4K.
    static class Recommended
    {
        // (list key, value) for this PC, and what it is: card, memory, threads, monitor.
        public static List<KeyValuePair<string, string>> For(out string pc)
        {
            double vram, ram = Machine.RamGB();
            string card = Machine.Card(out vram);
            int threads = Environment.ProcessorCount;
            pc = (card != null ? string.Format("{0} ({1:0} GB)", card, vram) : "no card found") + string.Format(", {0:0} GB RAM, {1} threads", Math.Ceiling(ram), threads);
            return For(card, vram, ram, threads, Screen.PrimaryScreen.Bounds.Height);
        }

        // The rules, for a card (null: none found) with `vram` GB, `ram` GB, `threads` and a monitor `height` lines tall.
        // 1.4 (owner: one rule for defaults, the console's): nothing by tier any more (no Series S, upscaler quality,
        // texture detail or 30 fps by the card's memory or the RAM); only what this PC's parts decide: the upscaler the
        // card runs (DLSS on RTX, else FSR). The Resolution is the row's default, Auto: the monitor's own size, whatever
        // its shape (owner 12-15; before, 1080p under 1440 lines and else 2560x1440, which gave ultrawide and 16:10
        // monitors side bars). It is still picked here, so a value this picked before (auto_values) and nobody changed
        // becomes Auto when the PC's parts change; a size the player chose is kept.
        public static List<KeyValuePair<string, string>> For(string card, double vram, double ram, int threads, int height)
        {
            List<KeyValuePair<string, string>> picks = new List<KeyValuePair<string, string>>();
            Action<string, string> pick = delegate(string k, string v) { picks.Add(new KeyValuePair<string, string>(k, v)); };
            pick("resolution", "auto");
            // Ray Reconstruction is left at its row's default, off, as in 1.2.4 (1.4: the 1.2.4 quality defaults).
            if (card != null) pick("upscaler", Coherent.Dlss(card) ? "dlss" : "fsr");
            return picks;
        }

        // What the settings depend on: when it changes (a new card, more RAM), they are set again.
        public static string Signature()
        {
            double vram;
            string card = Machine.Card(out vram);
            return string.Format("{0}|{1:0.#}|{2}|{3:0}|{4}", card, vram, Screen.PrimaryScreen.Bounds.Height, Math.Ceiling(Machine.RamGB()), Environment.ProcessorCount);
        }

        static Dictionary<string, string> AutoValues(Store store)
        {
            Dictionary<string, string> d = new Dictionary<string, string>();
            foreach (string part in store.Get("auto_values", "").Split(','))
            {
                int c = part.IndexOf(':');
                if (c > 0) d[part.Substring(0, c)] = part.Substring(c + 1);
            }
            return d;
        }

        // On a new PC (or the first start): sets the recommendations nobody chose; the status line's text, or null
        // when nothing changed.
        public static string ApplyIfNew(Store store)
        {
            string signature = Signature();
            if (store.Get("hw_signature", "") == signature) return null;
            store.Set("hw_signature", signature);
            string pc;
            List<KeyValuePair<string, string>> picks = For(out pc);
            Dictionary<string, string> auto = AutoValues(store);
            int set = 0, kept = 0;
            foreach (KeyValuePair<string, string> p in picks)
            {
                string was;
                bool free = !store.Has(p.Key) || (auto.TryGetValue(p.Key, out was) && was == store.Get(p.Key, ""));
                if (!free) { if (store.Get(p.Key, "") != p.Value) kept++; continue; }
                if (store.Get(p.Key, "") != p.Value) set++;
                store.Set(p.Key, p.Value);
                auto[p.Key] = p.Value;
            }
            List<string> parts = new List<string>();
            foreach (KeyValuePair<string, string> p in auto) parts.Add(p.Key + ":" + p.Value);
            parts.Sort(StringComparer.Ordinal);
            store.Set("auto_values", string.Join(",", parts.ToArray()));
            store.Save();
            if (set == 0) return null;
            return "Settings for this PC set (" + pc + ")" + (kept > 0 ? string.Format("; {0} of your own kept", kept) : "") + ".";
        }
    }


    // LARP_RT_POSITION_FETCH (crates/larp-gpu/src/posfetch.rs, shader_replace.rs), by larp's own rules.
    // The HDR tone mapper (larp-gpu tonemap.rs) needs its replacement files, which no package has since the rule of
    // 2026-12-15 (no shader files made from the game's programs): it comes back as larp's own in a later version.
    // Until then its row is greyed out with Later, unless the launcher's own environment names a replacement folder
    // (LARP_SHADER_REPLACE, research) that has the tone mapping's files, as larp itself decides.
    // shortcut: variables given in Further switches are not looked at, only the launcher's own environment (as PosFetch).
    static class ToneMapper
    {
        public const string Later = "Not available in this version: the HDR tone mapper is coming back in a later version. HDR output itself works (the HDR row).";

        public static bool Available()
        {
            string replace = Environment.GetEnvironmentVariable("LARP_SHADER_REPLACE");
            if (string.IsNullOrEmpty(replace) || replace.Trim() == "0" || replace.Trim() == "off" || replace.Trim() == "none") return false;
            return FilesIn(replace);
        }

        // Whether folder dir has a tone mapping replacement (<hash>.<stage>.hdr.dxil, or its .fast twin).
        public static bool FilesIn(string dir)
        {
            try
            {
                if (!Directory.Exists(dir)) return false;
                foreach (string f in Directory.GetFiles(dir))
                {
                    string n = Path.GetFileName(f).ToLowerInvariant();
                    if (n.EndsWith(".hdr.dxil") || n.EndsWith(".hdr.fast.dxil")) return true;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return false;
        }
    }

    static class PosFetch
    {
        // The preview runtime in D3D12-sm610\ beside larp.exe, or where larp copies it from (LARP_SM610_SDK, else
        // %LOCALAPPDATA%\dilih\sm610-preview\...), and the 6.10 replacement shaders: the replacement folder's
        // name with -610 (the folder LARP_SHADER_REPLACE names; with none named larp reads no replacements).
        // shortcut: variables given in Further switches are not looked at, only the launcher's own environment.
        public static bool Present(string larp)
        {
            if (larp == null) return false;
            string bin = Path.GetDirectoryName(larp);
            string sdk = Environment.GetEnvironmentVariable("LARP_SM610_SDK");
            string local = Environment.GetEnvironmentVariable("LOCALAPPDATA");
            if (string.IsNullOrEmpty(sdk) && !string.IsNullOrEmpty(local))
                sdk = Path.Combine(local, @"dilih\sm610-preview\agility\build\native\bin\x64");
            foreach (string dll in new string[] { "D3D12Core.dll", "d3d12SDKLayers.dll" })
                if (!File.Exists(Path.Combine(Path.Combine(bin, "D3D12-sm610"), dll))
                    && (string.IsNullOrEmpty(sdk) || !File.Exists(Path.Combine(sdk, dll))))
                    return false;
            string replace = Environment.GetEnvironmentVariable("LARP_SHADER_REPLACE");
            if (string.IsNullOrEmpty(replace) || replace == "0" || replace == "off" || replace == "none") return false;
            return Directory.Exists(replace.TrimEnd(Path.DirectorySeparatorChar, '/') + "-610");
        }

        // Windows Developer Mode, which the preview runtime needs (SetSDKVersion is refused without it).
        public static bool DeveloperMode()
        {
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock"))
                {
                    object v = k == null ? null : k.GetValue("AllowDevelopmentWithoutDevLicense");
                    return v is int && (int)v == 1;
                }
            }
            catch (Exception) { return false; }
        }
    }

    // The game's settings.ini in its data folder: the file larp reads at every start and its F10 menu changes
    // (crates\larp-hle\src\settings\file.rs: `key = value` lines, `;` or `#` comments, [section] headers).
    // The launcher's rows with an Ini key are read from it and written to it, so a change made in the game
    // shows here and one made here can be changed again in the game.
    static class GameIni
    {
        // A line's key and value, or null if it is not a `key = value` line.
        static string[] Entry(string line)
        {
            string t = line.Trim();
            int eq = t.IndexOf('=');
            if (eq <= 0 || t[0] == ';' || t[0] == '#' || t[0] == '[') return null;
            string v = t.Substring(eq + 1);
            int c = v.IndexOfAny(new char[] { ';', '#' });
            return new string[] { t.Substring(0, eq).Trim(), (c < 0 ? v : v.Substring(0, c)).Trim() };
        }

        public static Dictionary<string, string> Read(string file)
        {
            Dictionary<string, string> d = new Dictionary<string, string>();
            try
            {
                foreach (string line in File.ReadAllLines(file))
                {
                    string[] e = Entry(line);
                    if (e != null) d[e[0]] = e[1];
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return d;
        }

        // Each of `set` in place of its key's last line (a key the file lacks: under [picture]); every other
        // line stays. Nothing is written when nothing changes.
        // Returns why it could not be written (null: written, or nothing to write): the window says so (1.4).
        public static string Write(string file, Dictionary<string, string> set)
        {
            try
            {
                List<string> lines = File.Exists(file) ? new List<string>(File.ReadAllLines(file)) : new List<string>();
                bool changed = false;
                foreach (KeyValuePair<string, string> p in set)
                {
                    string key = p.Key;
                    // null: the key's lines taken out.
                    if (p.Value == null)
                    {
                        changed |= lines.RemoveAll(l => { string[] e = Entry(l); return e != null && e[0] == key; }) > 0;
                        continue;
                    }
                    int at = lines.FindLastIndex(l => { string[] e = Entry(l); return e != null && e[0] == key; });
                    if (at >= 0 && Entry(lines[at])[1] == p.Value) continue;
                    if (at >= 0) lines[at] = key + " = " + p.Value;
                    else
                    {
                        int head = lines.FindIndex(l => l.Trim() == "[picture]");
                        if (head < 0) { lines.Add("[picture]"); head = lines.Count - 1; }
                        lines.Insert(head + 1, key + " = " + p.Value);
                    }
                    changed = true;
                }
                if (!changed) return null;
                Directory.CreateDirectory(Path.GetDirectoryName(file));
                File.WriteAllLines(file, lines.ToArray(), new UTF8Encoding(false));
                return null;
            }
            catch (IOException e) { return e.Message; }
            catch (UnauthorizedAccessException e) { return e.Message; }
        }

        // The key's lines taken out of the file, each with the comment lines right above it (its own) and the blank
        // line before those; every other line stays. True: the file was changed.
        public static bool Drop(string file, string key)
        {
            try
            {
                if (!File.Exists(file)) return false;
                List<string> lines = new List<string>(File.ReadAllLines(file));
                bool changed = false;
                for (int n = lines.Count - 1; n >= 0; n--)
                {
                    string[] e = Entry(lines[n]);
                    if (e == null || e[0] != key) continue;
                    int from = n;
                    while (from > 0 && (lines[from - 1].TrimStart().StartsWith(";") || lines[from - 1].TrimStart().StartsWith("#"))) from--;
                    if (from > 0 && lines[from - 1].Trim().Length == 0) from--;
                    lines.RemoveRange(from, n - from + 1);
                    n = from;
                    changed = true;
                }
                if (changed) File.WriteAllLines(file, lines.ToArray(), new UTF8Encoding(false));
                return changed;
            }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
        }
    }

    // The controllers `larp pads` lists (SDL3's view, else XInput's and larp's own PlayStation reader), for
    // the Controls page's line and its entry in the sidebar. Its lines: `sdl <what>` or `sdl missing <why>`,
    // then `pad <type> <source> <name>` (crates\larp-hle\src\modules\gameinput\sdl.rs, list).
    static class Pads
    {
        public class Pad { public string Type, Source, Name; }

        // larp.exe's answer, or null when it did not give one within 5 s.
        public static string Ask(string larp)
        {
            try
            {
                ProcessStartInfo i = new ProcessStartInfo(larp, "pads");
                i.WorkingDirectory = Path.GetDirectoryName(larp);
                i.UseShellExecute = false; i.CreateNoWindow = true; i.RedirectStandardOutput = true;
                AdminRun.NoVise(i);
                using (Process p = Process.Start(i))
                {
                    System.Threading.Tasks.Task<string> said = p.StandardOutput.ReadToEndAsync();
                    if (!p.WaitForExit(5000)) { try { p.Kill(); } catch (InvalidOperationException) { } return null; }
                    return said.Wait(1000) ? said.Result : null;
                }
            }
            catch (Exception) { return null; }
        }

        public static List<Pad> Parse(string said)
        {
            List<Pad> pads = new List<Pad>();
            foreach (string line in (said ?? "").Split('\n'))
            {
                string[] w = line.Trim().Split(new char[] { ' ' }, 4);
                if (w.Length == 4 && w[0] == "pad") pads.Add(new Pad { Type = w[1], Source = w[2], Name = w[3] });
            }
            return pads;
        }

        static string Kind(string type)
        {
            switch (type)
            {
                case "ps5": return "PlayStation 5";
                case "ps4": return "PlayStation 4";
                case "ps3": return "PlayStation 3";
                case "xbox360": case "xboxone": return "Xbox";
                case "switch": return "Nintendo Switch";
                default: return "controller";
            }
        }

        // The sidebar's word for the pad in front (the page's line lists them all): the PlayStation pad's own
        // name, else its kind; with no pad, the keyboard. Short: the entry has room for a word.
        public static string Summary(List<Pad> pads)
        {
            if (pads.Count == 0) return "Keyboard";
            Pad first = pads.Find(p => p.Type == "ps5") ?? pads.Find(p => p.Type == "ps4") ?? pads[0];
            string word = first.Type == "ps5" ? (first.Name.Contains("Edge") ? "DualSense Edge" : "DualSense") : first.Type == "ps4" ? "DualShock 4" : Kind(first.Type);
            return word;
        }

        // The Controls page's line: what is connected, and SDL3.dll when it is missing.
        public static string Status(List<Pad> pads, bool sdl)
        {
            List<string> each = new List<string>();
            foreach (Pad p in pads) each.Add(p.Name + " (" + Kind(p.Type) + (p.Source.EndsWith("bluetooth") ? ", Bluetooth" : "") + ")");
            string line = pads.Count == 0 ? "No controller connected: keyboard and mouse." : "Connected: " + string.Join(", ", each.ToArray()) + ".";
            if (DualSenseOnly(pads) != null) line += " Adaptive triggers and haptics are DualSense only.";
            return sdl ? line : line + " PlayStation controllers need SDL3.dll beside larp.exe.";
        }

        // Why the DualSense's rows (adaptive triggers, their strength, haptics) are greyed out: a DualShock 4
        // and no DualSense connected; null otherwise.
        public static string DualSenseOnly(List<Pad> pads)
        {
            return pads.Exists(p => p.Type == "ps4") && !pads.Exists(p => p.Type == "ps5") ? "DualSense only: a DualShock 4 has no adaptive triggers or haptics." : null;
        }
    }

    static class Settings
    {
        // Preview the input to the upscaler. Only DLAA can use the extended tile grid.
        public static string[] QualityNames(string resolution, bool extendedDlaa = false)
        {
            string[] side = Resolved(resolution).Split('x');
            int width = int.Parse(side[0]), height = int.Parse(side[1]);
            string[] names = { "DLAA", "Ultra quality", "Quality", "Balanced", "Performance", "Ultra performance" };
            // The renderer reads the selected scale as an f32 before converting it to f64.
            float[] scales = { 1, 0.77f, 2.0f / 3, 0.58f, 0.5f, 1.0f / 3 };
            double most = MostRenderScale(width, height);
            for (int n = 0; n < names.Length; n++)
            {
                double limit = n == 0 && extendedDlaa ? MostRenderScale(width, height, true) : most;
                double scale = Math.Min(scales[n], limit);
                bool capped = scales[n] > scale + 1e-6;
                // Keep 99.5% distinct from a full-sized picture at the tile limit.
                string percent = (scale * 100).ToString(capped && scale >= 0.995 ? "0.0" : "0", System.Globalization.CultureInfo.InvariantCulture);
                names[n] += string.Format("{0} {1}% · {2}x{3}", capped ? " (capped)" : "", percent, RenderSide(width, scale), RenderSide(height, scale));
            }
            return names;
        }

        // Match most_render_scale and ExtendedDlaa::plan in crates/larp-gpu/src/dlss.rs.
        // The stock limit is 3840 pixels wide and 32,767 tiles. Extended DLAA has
        // nine bits for the column and eight for the row, with at most 65,535 tiles.
        public static double MostRenderScale(int width, int height, bool extended = false)
        {
            int mostTiles = extended ? 65535 : 4 * 65535 / 8;
            double scale = Math.Min(1.0, (extended ? 8192.0 : 3840.0) / Math.Max(1, width));
            if (extended) scale = Math.Min(scale, 4096.0 / Math.Max(1, height));
            while (scale > 0.1 && Math.Ceiling(width * scale / 16) * Math.Ceiling(height * scale / 16) > mostTiles)
                scale -= 0.005;
            return scale;
        }

        static int RenderSide(int output, double scale)
        {
            int tiles = (int)Math.Floor(output * scale / 16 + 0.5);
            return 16 * Math.Max(1, Math.Min(tiles, output / 16));
        }

        // Ray Reconstruction uses the DLSS row too. A known fallback to FSR retains the stock limit.
        public static void SetQualityNames(Opt[] opts, bool supportsDlss)
        {
            Opt mode = Array.Find(opts, o => o.Key == "upscaler_mode");
            mode.NamesFor = s => QualityNames(Value(s, opts, "resolution"), supportsDlss
                && Value(s, opts, "console") == "series-x" && Value(s, opts, "upscaler") == "dlss"
                && FurtherOn(s, "LARP_NATIVE_5K") == true);
        }

        // "16:10", "21:9", "32:10", "32:9" or "48:9" for a size not 16:9, null for 16:9.
        public static string Shape(string size)
        {
            string[] side = size.Split('x');
            double wide = double.Parse(side[0]) / double.Parse(side[1]);
            return Math.Abs(wide - 1.6) < 0.05 ? "16:10" : wide <= 16.0 / 9 + 0.01 ? null : Math.Abs(wide - 3.2) < 0.1 ? "32:10" : wide > 4 ? "48:9" : wide > 3 ? "32:9" : "21:9";
        }

        // `text` ("WxH") as larp takes it (crates\larp-hle\src\settings\resolution.rs fit): narrower than 16:10
        // made 16:9 of its width, each side down to a multiple of 8, 1280x720 up to 8K's pixels and 16384 wide;
        // null if it is not such a size.
        public static string FitSize(string text)
        {
            string[] side = (text ?? "").ToLowerInvariant().Replace('*', 'x').Split('x');
            int w, h;
            if (side.Length != 2 || !int.TryParse(side[0].Trim(), out w) || !int.TryParse(side[1].Trim(), out h) || w <= 0 || h <= 0) return null;
            if ((long)w * 10 < (long)h * 16) h = w * 9 / 16;
            w -= w % 8; h -= h % 8;
            return w < 1280 || h < 720 || w > 16384 || (long)w * h > 7680L * 4320 ? null : w + "x" + h;
        }

        // The main display's size as larp's auto takes it (2560x1440 where it is not one).
        public static string Own()
        {
            return FitSize(Screen.PrimaryScreen.Bounds.Width + "x" + Screen.PrimaryScreen.Bounds.Height) ?? "2560x1440";
        }

        // A Resolution row's value as a size: auto is the main display's.
        public static string Resolved(string value)
        {
            return value == "auto" ? Own() : FitSize(value) ?? "2560x1440";
        }

        // `sizes` as larp takes them, each once, largest first.
        public static List<string> Listed(IEnumerable<string> sizes)
        {
            List<string> out_ = new List<string>();
            foreach (string v in sizes) { string f = FitSize(v); if (f != null && !out_.Contains(f)) out_.Add(f); }
            Func<string, long> pixels = v => long.Parse(v.Split('x')[0]) * long.Parse(v.Split('x')[1]);
            out_.Sort((a, b) => pixels(a) != pixels(b) ? pixels(b).CompareTo(pixels(a)) : int.Parse(b.Split('x')[0]).CompareTo(int.Parse(a.Split('x')[0])));
            return out_;
        }

        // larp's sizes (16:9, 16:10, 21:9, 32:9, 5K and 8K): the Resolution row offers them always.
        public static readonly string[] StandardSizes = { "7680x4320", "7680x2160", "5120x2880", "5120x2160", "3840x2400", "3840x2160", "5120x1440",
            "3840x1600", "3440x1440", "2560x1600", "3840x1080", "2560x1440", "2560x1080", "1920x1200", "1920x1080", "1664x936", "1280x720" };

        // The seven sizes LARP_EXTRA_RESOLUTIONS=1 adds (crates\larp-hle\src\settings\resolution.rs EXTRA_PRESETS, which
        // adds them to F10's list): 16:9 3200x1800, 16:10 1280x800, 2880x1800 and 3200x2000, 32:10 3840x1200, and three
        // 16:9 displays side by side, 5760x1080 and 7680x1440.
        public const string ExtraResolutionsSwitch = "LARP_EXTRA_RESOLUTIONS";
        public static readonly string[] ExtraSizes = { "7680x1440", "5760x1080", "3840x1200", "3200x2000", "3200x1800", "2880x1800", "1280x800" };

        // The Resolution row's sizes: larp's, the ExtraSizes when `extra`, and `displays` (the display's modes, every
        // monitor's size), each once as larp takes it, largest first.
        public static List<string> ResolutionSizes(IEnumerable<string> displays, bool extra)
        {
            List<string> sizes = new List<string>(StandardSizes);
            if (extra) sizes.AddRange(ExtraSizes);
            sizes.AddRange(displays);
            return Listed(sizes);
        }

        // A size typed in, for the Resolution row's Custom (null: cancelled).
        static string AskSize(string current)
        {
            using (Form f = new ScaledForm())
            {
                f.Text = "Custom resolution";
                f.FormBorderStyle = FormBorderStyle.FixedDialog;
                f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
                f.StartPosition = FormStartPosition.CenterParent;
                f.BackColor = Theme.Back;
                f.AutoScaleMode = AutoScaleMode.None;
                f.ClientSize = new Size(360, 132);
                Label said = Theme.Label("Width x height, for example 3440x1440. Odd sides are rounded down to a multiple of 8.", Theme.Small, Theme.Dim);
                said.SetBounds(16, 12, 328, 34);
                said.AutoSize = false;
                FieldBox field = new FieldBox(false);
                Speak.Name(field.Box, "Custom resolution", "Width x height, for example 3440x1440.");
                field.SetBounds(16, 50, 328, 28);
                field.Box.Text = current;
                Button ok = Theme.Button("OK", true), cancel = Theme.Button("Cancel", false);
                ok.SetBounds(172, 90, 84, 32);
                cancel.SetBounds(260, 90, 84, 32);
                string got = null;
                ok.Click += delegate
                {
                    got = FitSize(field.Box.Text);
                    if (got != null) { f.DialogResult = DialogResult.OK; f.Close(); }
                    else said.Text = "Not a size larp takes: 1280x720 up to 7680x4320 (8K's pixels).";
                };
                cancel.Click += delegate { f.Close(); };
                f.AcceptButton = ok; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { said, field, ok, cancel });
                return f.ShowDialog() == DialogResult.OK ? got : null;
            }
        }

        // Every row. A new one is one entry here: its group says where it is shown, Ini or Env where larp
        // reads it (launcher\tests check both against larp's source). Two values make segments, more a list,
        // unless Kind says otherwise; Notes are a line about each value in the open list, Tags a word beside it.
        // `extraResolutions`: the Resolution row also offers ExtraSizes (ExtraResolutions reads the switch).
        public static Opt[] Options(bool extraResolutions = false)
        {
            List<string> screens = new List<string>(), screenNames = new List<string>();
            Screen[] all = Screen.AllScreens;
            for (int n = 0; n < all.Length; n++)
            {
                Rectangle b = all[n].Bounds;
                screens.Add(all[n].DeviceName);
                screenNames.Add(string.Format("{0}: {1}x{2} at {3},{4}{5}", n + 1, b.Width, b.Height, b.X, b.Y, all[n].Primary ? " (main)" : ""));
            }
            // Auto (the main display's size), larp's sizes (16:9, 16:10, 21:9, 32:9, 5K and 8K; with
            // LARP_EXTRA_RESOLUTIONS=1 the seven ExtraSizes too), the main display's own modes and every monitor's size,
            // largest first, then Custom (a size typed in).
            string own = Own();
            List<string> displays = new List<string>(Display.Modes());
            foreach (Screen screen in all) displays.Add(screen.Bounds.Width + "x" + screen.Bounds.Height);
            List<string> sizes = ResolutionSizes(displays, extraResolutions);
            sizes.Insert(0, "auto");
            sizes.Add("custom");
            List<string> sizeNames = sizes.ConvertAll(v => v == "auto" ? "Auto (this display, " + own + ")" : v == "custom" ? "Custom size..." : v);
            const string f10 = " Also in the game's F10 menu: a change made there shows here.";
            List<Opt> list = new List<Opt>();

            // ---- the rows, each on its page (Group). This order is the order of settings.ini's lines: keep it ----
            Opt resolution = new Opt(Group.Display, "resolution", "Resolution", "auto", sizes.ToArray(), sizeNames.ToArray(),
                "The game's output size: its window and everything sized from it. Auto, the default, is the main display's size. Any size from 1280x720 to 8K works (Custom: type one); odd sides are rounded down to a multiple of 8, and a 4:3 or 5:4 size is shown as 16:9 with bars. The game takes it at its start: a change (here or in F10) is used at the next Play. A 21:9 or 32:9 size is for an ultrawide monitor with Borderless fullscreen; the HUD stays a centered 16:9 (the HUD rows below move the radar). Check Upscaler quality for the render size. By default, the game caps it at 4K even on larger displays." + f10)
                { Ini = "resolution", Takes = v => v != null && FitSize(v) == v, Custom = AskSize,
                  Tags = sizes.ConvertAll(v => v == "auto" || v == "custom" ? null : v != own ? Shape(v) : Shape(v) == null ? "this display" : Shape(v) + ", this display").ToArray() };
            resolution.NamesFor = s => { string[] n = (string[])sizeNames.ToArray(); if (Array.IndexOf(sizes.ToArray(), resolution.Of(s)) < 0) n[n.Length - 1] = "Custom: " + resolution.Of(s); return n; };
            list.Add(resolution);
            list.Add(new Opt(Group.Display, "window", "Display mode", "borderless",
                new string[] { "borderless", "window" },
                new string[] { "Borderless fullscreen", "Windowed" },
                "Borderless fullscreen: the game makes its window borderless over its display as it starts. Alt+Enter in the game switches back and forth at any time. larp has no exclusive fullscreen."));
            // Only with a second display: once the game's window appears, it is moved there.
            if (all.Length > 1)
                list.Add(new Opt(Group.Display, "display", "Display", Screen.PrimaryScreen.DeviceName, screens.ToArray(), screenNames.ToArray(),
                    "The monitor or TV the game is shown on. Once the game's window appears, it is moved there. Choose a resolution of that display's size for a sharp picture (1920x1080 for a 1080p TV)."));
            list.Add(new Opt(Group.Display, "hdr", "HDR", "off",
                new string[] { "off", "on" },
                new string[] { "Off (SDR)", "HDR10" },
                "HDR10 output: with Windows' HDR on for the display, the game renders HDR and larp shows it in HDR10 at the display's own brightness; with Windows' HDR off it stays SDR. The HUD's white: HDR_PAPER_WHITE (80 to 500 nits, 150) in Further switches; the peak: HDR_MAX_NITS.") { Env = "LARP_HDR", Sets = new string[] { null, "1" } });
            // F10's hdr_tonemap (larp-gpu tonemap.rs), only with HDR on. In no tier: off stays the default. Greyed out
            // (ToneMapper.Later) in a build without its files: it comes back in a later version.
            list.Add(new Opt(Group.Display, "hdr_tonemap", "HDR tone mapper", "off",
                new string[] { "off", "game", "renodrt", "aces", "dice", "reinhard" },
                new string[] { "Off", "Game's curve", "RenoDRT", "ACES", "DICE", "Reinhard" },
                "Tone mapping and grading of the game's HDR picture before its HUD, built in. Only with HDR on (the row above). RenoDRT is the reference; Game's curve keeps the game's own curve with the grading; Off leaves the game's picture untouched. The peak and the grading are rows of the game's F10 menu (Display page). Its shaders are read when the game starts: turned on in F10 while it was off, it takes effect at the next start." + f10)
                { Ini = "hdr_tonemap", Notes = new string[] { "The game's own HDR picture, untouched.", "The game's own curve, with F10's grading.", "The reference.", null, null, null },
                  Disabled = ToneMapper.Available() ? null : ToneMapper.Later });
            list.Add(new Opt(Group.Upscaling, "upscaler", "Upscaler", "dlss",
                new string[] { "dlss", "fsr", "dittosr", "off" },
                new string[] { "NVIDIA DLSS", "AMD FSR", "DittoSR", "Off" },
                "What upscales the picture: NVIDIA DLSS (RTX cards), AMD FSR (FSR 4 on the AMD cards that have it, else 3.1), or Off: the game's own anti-aliasing (TAA) at the Render scale (upscaler off) row's size, 100% native; frame generation and sharpening work with it too. On GTX, AMD and Intel cards DLSS gives FSR. DLSS runs NVIDIA's transformer model on RTX 40 and 50 cards and the lighter CNN model (preset E, several ms a frame less) on RTX 20 and 30 cards, by itself; DLSS_PRESET=M (or K, E) in Further switches picks one. Ray Reconstruction is the row below." + f10)
                { Ini = "upscaler", Notes = new string[] { "RTX cards.", "Any card. FSR 4 on the AMD cards that have it, else 3.1.", "Not shipped with larp: its dittosr folder beside larp.exe.", "The game's own anti-aliasing (TAA) at Render scale (upscaler off); 100% = native." } });
            // Owner 2026-12-06: Ray Reconstruction a row of its own under DLSS, with its model. settings.ini keeps
            // one key for both (upscaler = dlss-rr): Pull and Push turn it into these two rows and back.
            // Off by default, as in 1.2.4 (1.4: the 1.2.4 quality defaults; 1.3 had it on for RTX cards).
            list.Add(new Opt(Group.Upscaling, "rr", "Ray Reconstruction", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "With NVIDIA DLSS only: DLSS Ray Reconstruction denoises the ray tracing as it upscales, for cleaner reflections, shadows and bounce light, at about 2 ms more card time a frame (RTX 5080). Its render size is the Upscaler quality row's. With another upscaler, or on an AMD or Intel card, it does nothing." + f10)
                { Notes = new string[] { "Plain DLSS, the default.", "Cleaner ray tracing." } });
            list.Add(new Opt(Group.Upscaling, "rr_model", "RR model", "default",
                new string[] { "default", "d", "e", "f" },
                new string[] { "Default", "D", "E", "F" },
                "Which of NVIDIA's Ray Reconstruction models runs, when Ray Reconstruction is on. Default lets the driver choose. D, E and F are NVIDIA's other models, not yet compared in larp: try one if fire, smoke or water looks smeared.")
                { Env = "LARP_DLSS_RR_PRESET", Sets = new string[] { null, "d", "e", "f" },
                  Notes = new string[] { "The driver's choice.", "NVIDIA's model D.", "NVIDIA's model E.", "NVIDIA's model F." } });
            list.Add(new Opt(Group.Upscaling, "upscaler_mode", "Upscaler quality", "performance",
                new string[] { "dlaa", "ultra quality", "quality", "balanced", "performance", "ultra performance" }, QualityNames("2560x1440"),
                "The percentage and size show the input to DLSS or FSR. When capped, lighting and tile limits reduce the render size even for DLAA. The output resolution stays the same." + f10)
                { Ini = "upscaler_mode",
                  Notes = new string[] { "Uses the largest supported render size.", "May match DLAA when capped.", "Sharper, more work for the card.", "Between Quality and Performance.", "Less work for the card.", "The softest picture, the least work." } });
            // Upscaler off: the game's own TAA at this size (1.3); the texts are settings.ini's (F10's) own.
            list.Add(new Opt(Group.Upscaling, "taa_scale", "Render scale (upscaler off)", "default",
                new string[] { "default", "1/2", "2/3", "3/4", "4/5", "5/6", "7/8", "9/10", "11/12", "14/15", "29/30", "1/1" },
                new string[] { "Default (67%)", "50%", "67%", "75%", "80%", "83%", "88%", "90%", "92%", "93%", "97%", "100% (native)" },
                "With Upscaler off: the game's own anti-aliasing (TAA) at this render size, each side as a part of the output's. 100% is native: the output's size, anti-aliased by the game's TAA, no upscaling. Default is the game's own two thirds. With DLSS or FSR, Upscaler quality sets the size instead. Frame generation and Sharpening work with it." + f10)
                { Ini = "scaling_mode", Notes = new string[] { "The game's own: two thirds of the output (on a size not among the game's own five, such as 21:9 or 16:10, larp's native display mode makes it the full size).", null, null, null, null, null, null, null, null, null, null, "Native: the game's TAA at the output's size. The heaviest." } });
            list.Add(new Opt(Group.FrameGen, "framegen", "Frame generation", "off",
                new string[] { "off", "2x", "3x", "4x" },
                new string[] { "Off", "2x", "3x", "4x" },
                Settings.FrameGenHint + f10)
                { Ini = "frame_generation", Kind = Kind.Segments });
            // 1.4 (owner): "smooth shouldn't be fps limited and cap should be". Frame rate cap below is used only with Cap
            // (Opt.Idle greys it out with Off, Settings.FpsNeedsCap says why; Smooth holds it too since the 1.5 pacing rework, but not 60:
            // larp's LARP_SMOOTH_CAP). Off is the default since 1.4.1 (owner).
            list.Add(new Opt(Group.FrameGen, "pacing", "Frame pacing", "off",
                new string[] { "off", "smooth", "cap" },
                new string[] { "Off", "Smooth", "Cap" },
                "Off (the default): no frame-rate cap and no smoothing, the game runs as fast as it can and each frame shows as soon as it's ready. Smooth: a frame that comes out clearly quicker than the last few is held a little (a tenth of a frame at most), so frame times stay even; the Frame rate cap below holds too, except 60 (use Cap for a 60 cap). Cap: the game's frames are held to the Frame rate cap below, at even steps." + f10)
                { Ini = "frame_pacing", Notes = new string[] { "No frame-rate cap and no smoothing; frames show as soon as they're ready.", "Frame times evened out; held to the Frame rate cap unless it is 60.", "Held to the Frame rate cap." } });
            list.Add(new Opt(Group.FrameGen, "fps", "Frame rate cap", "60",
                new string[] { "30", "40", "60", "72", "90", "100", "120", "144", "165", "180", "240", "300" },
                new string[] { "30 fps", "40 fps", "60 fps", "72 fps", "90 fps", "100 fps", "120 fps", "144 fps", "165 fps", "180 fps", "240 fps", "300 fps" },
                "With Frame pacing at Cap or Smooth: the frames a second the game is held to, its frame interval and the least step of its game clock. The console's are 30, 40 and 60; above 60 larp's clock runs at the cap. 30 and 40 hold the game's real frames there however fast the card is: frame generation multiplies the pictures you see, not how the game responds. In Smooth, caps other than 60 are kept; use Cap for a 60 cap. With pacing Off (the default) there is no cap and this value is kept for Cap and Smooth." + f10)
                { Ini = "frame_rate" });
            list.Add(new Opt(Group.Picture, "raytracing", "Ray tracing", "auto",
                new string[] { "auto", "ultra", "high", "medium", "low", "custom" },
                new string[] { "Auto", "Ultra", "High", "Medium", "Low", "Custom (set in F10)" },
                "The game's ray-traced shadows: the sun's, the lamps' and those of moving things and distant lights, and the detail of the structures the rays are traced through. Auto is the game's own for the console chosen (Low structures on Series S, High on Series X), the default. Ultra, High and Medium set values the consoles don't use (structures or distant-light shadows) and ask first, as F10 marks such values beside them. Every preset keeps sun and lamp shadows at Low, the consoles' own; higher levels of them are heavier and have known issues (hair casts no shadow in the sun; black 16 x 16 blocks in lamp shadows, #244), and are chosen in F10 (Ray tracing page) or settings.ini. Any mix set there shows as Custom and Play leaves it alone.")
                {
                    // Auto writes `default` for each key, which runs the title's own for the console chosen (larp-game
                    // settings.rs CONSOLE_DEFAULTS). Every preset keeps sun and lamp shadows at Low, the consoles' own;
                    // larp no longer holds them there (the rework, owner 12-15): F10 and settings.ini take every level,
                    // which reads here as Custom and is left alone.
                    Inis = new string[] { "rt_directional_shadows", "rt_local_shadows", "bvh_quality", "rt_dynamic_shadows", "rt_lod_light_shadows" },
                    Presets = new string[][] {
                        new string[] { "default", "default", "default", "default", "default" },
                        // Sun and lamp shadows Low in every preset (owner 2026-12-09: the sun's Low lets hair cast its
                        // shadow; from Medium up, black 16 x 16 blocks in lamp shadows until fixed). A preset's choice,
                        // not a lock.
                        new string[] { "low", "low", "ultra", "on", "on" },
                        new string[] { "low", "low", "high", "on", "on" },
                        new string[] { "low", "low", "medium", "default", "default" },
                        new string[] { "low", "low", "low", "default", "off" },
                        null },
                    // The structures' console tag (RenderMarks.Tag): High is Series X's own, Low Series S's.
                    Tags = new string[] { null, null, RenderMarks.Tag("bvh_quality", "high"), null, RenderMarks.Tag("bvh_quality", "low"), null },
                    Notes = new string[] { "The game's own for the console chosen (Series S or Series X).", "The most detailed ray-tracing structures (sun and lamp shadows stay Low).", "More detailed structures than Medium.", "Between Low and High.",
                        "Less detailed structures, no distant-light shadows; sun and lamp shadows stay Low.", "A mix chosen in the F10 menu: Play leaves it as it is." }
                });
            list.Add(new Opt(Group.Game, "console", "Console", "series-x",
                new string[] { "series-x", "series-s" },
                new string[] { "Xbox Series X", "Xbox Series S (lighter)" },
                "The console the game is told it runs on. Series S sets the game's lighter settings and a smaller budget for streamed textures."));

            list.Add(new Opt(Group.Game, "first_person", "First person", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "The view from the character's eyes, on foot and driving (game build 1.0.2.1). F7 in the game switches it at any time." + f10) { Ini = "first_person" });

            // ---- Picture, with the sharpening rows on Upscaling ----
            // On by default, as the game ships (1.3). Off is settings.ini's vignette = off, which larp reads before it
            // translates the game's shaders and F10's Display page changes too (before the rework the row set
            // LARP_NO_VIGNETTE=1, which F10 could not change; a stored Off is written to settings.ini at Play).
            list.Add(new Opt(Group.Picture, "vignette", "Vignette", "on",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "The game's darkening toward the screen's edges, on as the game ships it. Off takes it out; nothing else in the picture changes. Takes effect at the next start." + f10) { Ini = "vignette" });
            // The game's own effects: Off leaves one out (LARP_NO_...=1).
            string[] effects = {
                "gradient", "Screen gradient", "LARP_NO_SCREEN_GRADIENT", "The game's dark screen edges: the colour gradients down and across the screen that darken the top, bottom and sides, most at night.",
                "overlay", "Screen overlay", "LARP_NO_SCREEN_OVERLAY", "The full-screen texture the game blends over the picture.",
                "flare", "Lens flare", "LARP_NO_LENS_FLARE", "The game's lens flares: the ghosts and halos of bright light and the star streaks of bright points.",
                "dof", "Depth of field", "LARP_NO_DOF", "The blur of what is nearer or farther than the focus. Off: everything in focus." };
            for (int n = 0; n < effects.Length; n += 4)
            {
                // #203: Off gave some players blocks in the sky around the sun. A known issue the row's Off names; the row
                // is a player's to choose (held On from 1.3 until the rework, owner 12-15).
                bool known = effects[n] == "gradient";
                list.Add(new Opt(Group.Picture, effects[n], effects[n + 1], "on",
                    new string[] { "off", "on" },
                    new string[] { "Off", "On" }, effects[n + 3] + (known ? " Known issue with Off: blocks in the sky around the sun for some players (#203)." : ""))
                    { Env = effects[n + 2], Sets = new string[] { "1", null },
                      Notes = known ? new string[] { "Known issue: blocks in the sky around the sun for some players (#203).", null } : null });
            }
            list.Add(new Opt(Group.Upscaling, "sharpening", "Sharpening", "off",
                new string[] { "off", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1" },
                new string[] { "Off", "0.1", "0.2", "0.3 (light)", "0.4", "0.5 (medium)", "0.6", "0.7", "0.8 (strong)", "0.9", "1.0" },
                "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's or AMD CAS's under DLSS (DLSS sharpener, below), and the same on the game's own anti-aliasing (TAA) with Upscaler off." + f10) { Ini = "upscaler_sharpening", Kind = Kind.Slider });
            list.Add(new Opt(Group.Upscaling, "lumasharpen", "Luma sharpen", "0",
                new string[] { "0", "0.2", "0.4", "0.65", "0.8", "1.0" },
                new string[] { "Off", "0.2", "0.4 (light)", "0.65 (medium)", "0.8", "1.0 (strong)" },
                "Sharpening of the finished picture's brightness after the game's colour grading, before the HUD. Works with any upscaler.") { Env = "LARP_LUMASHARPEN", Kind = Kind.Slider });
            list.Add(new Opt(Group.Picture, "vibrance", "Vibrance", "0",
                new string[] { "-0.3", "-0.15", "0", "0.15", "0.3", "0.5" },
                new string[] { "-0.3 (less colour)", "-0.15", "Off", "0.15 (light)", "0.3 (medium)", "0.5 (strong)" },
                "More colour in dull colours than in vivid ones, after the game's colour grading, before the HUD. Greys stay grey. Left of Off: less colour.") { Env = "LARP_VIBRANCE", Kind = Kind.Slider });
            list.Add(new Opt(Group.Picture, "exposure", "Exposure", "0.0",
                new string[] { "-2.0", "-1.5", "-1.0", "-0.75", "-0.5", "-0.25", "0.0", "+0.25", "+0.5", "+0.75", "+1.0", "+1.5", "+2.0" },
                new string[] { "-2.0 EV", "-1.5 EV", "-1.0 EV", "-0.75 EV", "-0.5 EV", "-0.25 EV", "Off", "+0.25 EV", "+0.5 EV", "+0.75 EV", "+1.0 EV", "+1.5 EV", "+2.0 EV" },
                "The finished picture's brightness, in EV: left darker, right brighter." + f10) { Ini = "exposure", Kind = Kind.Slider });
            list.Add(new Opt(Group.Picture, "textures", "Texture detail", "full",
                new string[] { "full", "1 level down", "2 levels down" },
                new string[] { "Full", "1 level down", "2 levels down" },
                "Streamed textures one or two levels coarser than the game asks for: for a card whose memory fills. Each level down takes about three quarters off the nearest textures' memory." + f10)
                { Ini = "texture_detail", Kind = Kind.Segments });

            // ---- the HUD and the performance panel (Display), Game, Controls, Frame generation, Upscaling and Advanced ----
            list.Add(new Opt(Group.Display, "hud_placement", "HUD placement", "centered",
                new string[] { "centered", "screen edges" },
                new string[] { "Centered", "Radar at the screen's edge" },
                "With a 21:9 or 32:9 resolution: the radar stays with the rest of the HUD in the centered 16:9, or goes to the screen's left edge. Nothing changes at a 16:9 resolution." + f10) { Ini = "hud_placement" });
            list.Add(new Opt(Group.Display, "hud_scale", "HUD scale", "100%",
                new string[] { "50%", "75%", "100%", "125%", "150%" },
                new string[] { "50%", "75%", "100%", "125%", "150%" },
                "With a 21:9 or 32:9 resolution: the radar's size, anchored at the bottom left. Nothing changes at a 16:9 resolution." + f10) { Ini = "hud_scale", Kind = Kind.Segments });
            list.Add(new Opt(Group.Display, "perf_position", "Performance panel", "top left",
                new string[] { "top left", "top centre", "top right", "bottom left", "bottom centre", "bottom right" },
                new string[] { "Top left", "Top centre", "Top right", "Bottom left", "Bottom centre", "Bottom right" },
                "Where the performance panel (F1 or F9 in the game) sits on the picture. Its layout and background are in the F10 menu's Performance overlay page." + f10) { Ini = "perf_position" });
            list.Add(new Opt(Group.Display, "perf_size", "Panel size", "100%",
                new string[] { "75%", "100%", "125%", "150%", "175%", "200%" },
                new string[] { "75%", "100%", "125%", "150%", "175%", "200%" },
                "The performance panel's size; its text is drawn at that size, sharp at every one." + f10) { Ini = "perf_size", Kind = Kind.Segments });
            list.Add(new Opt(Group.Game, "intro", "Intro", "skip",
                new string[] { "skip", "play" },
                new string[] { "Skip, straight to the menu", "Play" },
                "Skip: the game starts with -skipToIIS, past the intro. Play: without it, so the game's own intro plays first."));
            // Off by default (owner, 1.3: they show the game's own graphics and dev settings); On is
            // LARP_GRAPHICS_MENU=1. First person in the View cycle is not this
            // row's: the View cycle has third-person views only unless LARP_VIEW_FIRST_PERSON=1.
            list.Add(new Opt(Group.Game, "native_menus", "Game's hidden menus", "off",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "Off (the default): the game's menus as the game ships them. On: the game's own Graphics and Dev settings tabs (Dev has the game's FPS / CPU / GPU counter) and its First-Person control settings (ReVIctory's), for testing. The View button cycles third-person views only either way; first person is F7, or holding View on a controller (its own option). LARP_VIEW_FIRST_PERSON=1 in Further switches puts First Person back in the View cycle.")
                { Env = "LARP_GRAPHICS_MENU", Sets = new string[] { "1", null } });
            // Off by default (owner 12-12: the player's choice; 1.4.0 had it on): On is LARP_VISE=1, Off LARP_VISE=0 (larp's
            // own default is off too). Not in the package (owner 12-12): Add-ons > VISE > Install downloads it. A stored
            // "on" (picked, or VISE's Install) stays on.
            list.Add(new Opt(Group.Addons, "vise", "VISE mods", "off",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "Starts VISE, a script extender and mod loader (someone else's, MIT licence, not part of larp and not in the package: Add-ons > VISE > Install downloads it into bin\\vise\\): Luau scripts in bin\\vise\\scripts\\ (the autosave script is installed there from the VISE page, only when you ask), C++ plugins in bin\\vise\\plugins\\, file overrides in bin\\vise\\mods\\, its menu on F4 or Insert. Off (the default): not started. On: started with the game, once it is installed.")
                { Env = "LARP_VISE", Sets = new string[] { "1", "0" } });
            // 1.3.2 (owner: "in the launcher just have a simple keyboard and mouse or controller button to select mode
            // then the options for each"): the mode, then only its rows (Settings.ShownIn). Keyboard & Mouse is 1.3.1's
            // default (LARP_CONTROLS unset: auto, a pad still plays); Controller is LARP_CONTROLS=pad.
            list.Add(new Opt(Group.Controls, "controls", "Play with", "kbm",
                new string[] { "kbm", Settings.PadMode },
                new string[] { "Keyboard & Mouse", "Controller" },
                "Keyboard & Mouse: the keyboard and mouse play, and a controller still works when you pick it up (the button prompts follow the device you use). Controller: the controller plays; the mouse is not captured and its cursor hides over the game, and the prompts show the controller's buttons. Only the options of the mode picked are shown here. Taken at the next Play. A new install starts on Controller when a controller is connected at the launcher's first start.")
                { Env = "LARP_CONTROLS", Sets = new string[] { null, "pad" } });
            list.Add(new Opt(Group.Controls, "prompts", "Button prompts", "auto",
                new string[] { "auto", "xbox", "playstation", "keys" },
                new string[] { "Automatic", "Xbox", "PlayStation", "Keyboard key caps" },
                "The button pictures in the game's prompts, set at the start." + f10)
                // settings.ini's button_prompts, as F10's Button prompts (the rework, owner 12-15: until then the row was
                // LARP_PROMPTS, which fixed F10's row for the run whenever it was not Automatic).
                { Ini = "button_prompts",
                  Notes = new string[] { "Follows the device you use: keyboard keys with mouse and keyboard, the pad's buttons with a controller (PlayStation symbols for a DualSense or DS4, else Xbox's).", null, null, "The keys and mouse buttons bindings.ini binds." } });
            list.Add(new Opt(Group.Controls, "pad_rumble", "Rumble", "on",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "The controller's vibration motors, a DualSense's and DualShock 4's too. They stop while the game is not the window in front." + f10) { Mode = Settings.PadMode, Ini = "pad_rumble" });
            // Owner, 1.3: off by default. larp-hle gameinput/viewhold.rs; every pad larp reads, mouse and keyboard on or off.
            list.Add(new Opt(Group.Controls, "pad_first_person_hold", "Hold for 1st person", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "Hold the camera button to switch first person on and off (the camera button's taps cycle the third-person views). The controller's way into first person: hold its camera button (View on Xbox, Create or the touchpad press on PlayStation) half a second and first person switches, as F7 does, with no extra camera step; a tap reaches the game when the button comes up. In menus, the map and pause the button works as before. Works with every controller, mouse and keyboard on or off; the keyboard is not affected." + f10)
                { Mode = Settings.PadMode, Ini = "pad_first_person_hold" });
            list.Add(new Opt(Group.Controls, "ds_triggers", "Adaptive triggers", "default",
                new string[] { "default", "on", "off" },
                new string[] { "Automatic", "On", "Off" },
                "A DualSense's triggers push back as on the PlayStation: weapons, the R2 notch when driving, trigger rumble. Released when the game loses focus or ends." + f10)
                { Mode = Settings.PadMode, Ini = "ds_triggers", Notes = new string[] { "On when a DualSense is connected at the start.", null, null } });
            list.Add(new Opt(Group.Controls, "ds_trigger_strength", "Trigger strength", "100%",
                new string[] { "100%", "75%", "50%", "25%" },
                new string[] { "Full", "75%", "50%", "25%" },
                "How hard a DualSense's adaptive triggers push back: the game's own strength, or less. Every effect stays, only weaker." + f10) { Mode = Settings.PadMode, Ini = "ds_trigger_strength", Kind = Kind.Segments });
            list.Add(new Opt(Group.Controls, "ds_haptics", "Haptics", "on",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "A DualSense connected by USB plays the PlayStation version's haptic effects on its actuators (through the controller's audio device); on Bluetooth the F10 menu's Haptics over Bluetooth (test, on) sends them in the pad's own reports. On by default since 1.3; without a DualSense nothing happens. Off: the motors only, as before." + f10) { Mode = Settings.PadMode, Ini = "ds_haptics" });
            list.Add(new Opt(Group.Controls, "ds_lightbar", "Light bar", "default",
                new string[] { "default", "magenta", "red", "amber", "white", "off" },
                new string[] { "Game colours", "Magenta", "Red", "Amber", "White", "Off" },
                "The light bar of a DualSense or DualShock 4: the game's colours (the PlayStation version's magenta, police red and blue), a fixed colour, or off (left as the pad has it)." + f10)
                { Mode = Settings.PadMode, Ini = "ds_lightbar", Notes = new string[] { "Magenta, and the colours the game sets.", "Magenta, fixed.", null, null, null, null } });
            // Mouse and keyboard (larp-frontier's): native, the game's own controls read the keys of bindings.ini.
            list.Add(new Opt(Group.Keyboard, "mnk", "Mouse and keyboard", "on",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "On: the game reads the keys and mouse buttons itself, as on a PC (native mouse and keyboard), from bindings.ini beside larp.exe (Key bindings below, or F10 > Controls in the game): keys bound to a controller button do everything that button does, keys bound to an action by name only that (driving, flying, menus...). Mouse look is 1:1: the mouse turns the camera like a PC game's, raw input, no acceleration, no smoothing, no dead zone (Look sensitivity below and F10 > Controls set how far). It points and clicks in the game's menus and drags the map; F2 frees the pointer. Use the control scheme the file is for (Default, or Classic) in the game's Settings > Controls. Off: larp's plain keyboard stand-in pad (controls.ini's keys, if you have one). A controller works either way."));
            // 1.4 (owner, 12-12): the look and aiming sensitivity rows back (1.3.2's), as larp scales on top of F10's.
            string[] sensValues = { "0.1", "0.25", "0.5", "0.75", "1", "1.25", "1.5", "2", "3" };
            string[] sensNames = { "0.1", "0.25", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0" };
            string[] sensSets = { "0.1", "0.25", "0.5", "0.75", null, "1.25", "1.5", "2", "3" };
            list.Add(new Opt(Group.Keyboard, "mouse_sens", "Look sensitivity", "1", sensValues, sensNames,
                "How far the camera turns for a mouse movement, times F10 > Controls' Mouse sensitivity (bindings.ini's Sensitivity): 1.0 leaves it as that has it (at 1.00 there, 0.086 degrees a mouse count); 0.1 or 0.25 for a mouse of very high DPI. The look stays 1:1 at every value: the turn in proportion to the mouse.")
                { Env = "LARP_MOUSE_LOOK_SCALE", Sets = sensSets, Kind = Kind.Slider });
            list.Add(new Opt(Group.Keyboard, "aim_sens", "Aiming sensitivity", "1", sensValues, sensNames,
                "The look sensitivity times this while aimed in (the right mouse button held), on top of F10 > Controls' Mouse sensitivity when aimed in; a scope's zoom slows it further, as the game does. 1.0 leaves it as F10 has it.")
                { Env = "LARP_MOUSE_AIM_SCALE", Sets = sensSets, Kind = Kind.Slider });
            list.Add(new Opt(Group.Keyboard, "mouse_confine", "Keep the mouse in the window", "on",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "With mouse and keyboard on: the pointer stays inside the game's window whenever it has the focus, in its menus, the map and F10 as well as in play, so a second screen, a click beside the window or a fast flick no longer takes the focus away (on), or only while the camera has it (off). F2 still frees it.")
                { Env = "LARP_MOUSE_CONFINE", Sets = new string[] { null, "0" } });
            list.Add(new Opt(Group.Keyboard, "vehicle_auto_center", "Vehicle camera", "auto",
                new string[] { "auto", "off", "on" },
                new string[] { "Centre after 1.5 s", "Stay where turned", "The game's" },
                "In a vehicle with the mouse: the camera stays where the mouse turned it and centres behind the vehicle once the mouse is still 1.5 s, stays there, or centres as the game does with a pad.")
                { Env = "LARP_VEHICLE_AUTO_CENTER", Sets = new string[] { null, "off", "on" } });
            list.Add(new Opt(Group.Advanced, "vram_limit", "Video memory limit", "off",
                new string[] { "off", "90%", "85%", "80%", "75%", "70%", "65%", "60%", "55%", "50%" },
                new string[] { "Off", "90% of the card", "85% of the card", "80% of the card", "75% of the card", "70% of the card", "65% of the card", "60% of the card", "55% of the card", "50% of the card" },
                "Keeps larp under a share of the card's own memory (its kept textures and pools), leaving room for OBS, a browser or a second program. Off: the budget Windows gives. The game's settings.ini keeps it, so the F10 menu shows and changes the same.") { Ini = "vram_limit" });
            list.Add(new Opt(Group.FrameGen, "framegen_by", "Frame generator", "default",
                new string[] { "default", "dlss", "fsr", "mvfg", "ditto", "skodar" },
                new string[] { "Automatic", "DLSS", "AMD FSR", "MVFG", "Ditto", "Skodar" },
                "What generates the pictures of Frame generation. Skodar: NVIDIA's DLSS frame generation through Streamline, which shows and paces the frames; the Automatic choice where it runs (RTX 40 and 50). DLSS: NVIDIA's DLSS frame generation shown and paced by larp (or through Streamline with the backend below); RTX 40 and 50 cards, and RTX 20/30 with the MFG Unlocker (the game asks NVIDIA's driver). Skodar or DLSS where it is not there gives Automatic's (FSR on cards without DLSS frame generation). Each works with either upscaler. RTX 20/30 with a DLSS frame generation unlocker you installed yourself (third party, unsupported, single-player only): LARP_FG_UNLOCKER=auto in Further switches lets Automatic and Skodar try it, FSR if Streamline still refuses the card (docs\\vendor-support.md)." + f10)
                { Ini = "frame_generator", Notes = new string[] { Coherent.AutoNote, Coherent.DlssNote, "Any card; 2x.", "larp's own, from the game's motion vectors: any card, up to 4x.", null, Coherent.SkodarNote } });
            list.Add(new Opt(Group.FrameGen, "fg_backend", "Frame gen. backend", "native",
                new string[] { "native", "streamline" },
                new string[] { "Native", "NVIDIA Streamline" },
                "How the DLSS frame generator runs (Skodar always goes through Streamline). Native: larp's own through the driver, shown and paced by larp. NVIDIA Streamline: through the Streamline SDK (the Streamline folder under Folders, or a streamline folder beside larp.exe).") { Env = "LARP_FG_BACKEND", Sets = new string[] { null, "streamline" } });
            list.Add(new Opt(Group.FrameGen, "mfg_unlocker", "MFG Unlocker", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "Loads the MFG Unlocker mod (Add-ons > MFG Unlocker > Install gets it, or put its winmm.dll in bin\\mfg\\ or beside larp.exe; not part of larp): it unlocks DLSS frame generation where NVIDIA doesn't offer it: 2x on RTX 20/30 cards, 3x and 4x on RTX 40. RTX 50 cards need nothing. Off leaves a winmm.dll beside larp.exe unloaded.") { Env = "LARP_MFG_UNLOCKER", Sets = new string[] { "0", "1" } });
            list.Add(new Opt(Group.Upscaling, "sharpen_mode", "DLSS sharpener", "nis",
                new string[] { "nis", "cas" },
                new string[] { "NVIDIA Image Scaling", "AMD FidelityFX CAS" },
                "Which sharpener runs on DLSS's picture at the Sharpening row's strength. FSR always uses its own.") { Env = "LARP_SHARPEN_MODE" });
            // RC4.1 (owner 2026-12-10): the upscalers' own auto exposure, off since 1.3 (night brightness pumping).
            list.Add(new Opt(Group.Upscaling, "upscaler_auto_exposure", "Upscaler auto exposure", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "The upscaler (DLSS, Ray Reconstruction, FSR) measures the picture's brightness itself instead of using the game's exposure. Off (default): the game's exposure, no brightness pumping at night. On: the old way. The game takes it at its start: a change in F10 is used at the next Play." + f10)
                { Ini = "upscaler_auto_exposure", Notes = new string[] { "The game's exposure: no brightness pumping at night.", "The upscaler's own auto exposure, as before 1.3." } });
            list.Add(new Opt(Group.Advanced, "priority", "Process priority", "normal",
                new string[] { "normal", "above", "high" },
                new string[] { "Normal", "Above normal", "High" },
                "The priority Windows gives larp's process. Higher can steady frame times when other programs are busy.") { Kind = Kind.Segments });
            list.Add(new Opt(Group.Advanced, "precompile", "Prepare shaders", "auto",
                new string[] { "auto", "on", "off" },
                new string[] { "Before Play, when needed", "Before every Play (full check)", "Skip" },
                "Before the game starts, with the game closed and on every core, larp translates the game's shaders and makes its pipelines, with a progress bar here; then the game starts. When needed: after a first install, a larp, game or driver update, other settings, or new pipelines the last session used; otherwise Play starts at once. A run cut short goes on where it stopped. Skip: the game makes what is missing itself, with stutter. The F10 menu's Display page has it too.") { Ini = "prepare_shaders" });
            // larp.exe or larp-avx2.exe (1.4, launcher\CpuLevel.cs).
            list.Add(CpuLevel.Row());
            list.Add(new Opt(Group.Advanced, "log", "Log", "info",
                new string[] { "info", "full", "warn" },
                new string[] { "Minimal", "Full (for bug reports)", "Warnings only" },
                "What a run writes to its log file. Minimal: everything until the game world runs, then the fps lines, the performance summaries (fps, 1% low, long frames, memory) and warnings. Full also writes every 1 s and 5 s summary of larp's internals all along: for testers and bug reports. Warnings only still keeps the performance summaries. The last 8 logs are kept.") { Env = "LARP_LOG", Sets = new string[] { null, "full", "warn" } });
            // Appearance (1.4): the launcher's colours change at once (Theme.Use, MainForm.Restyle); larp's in-game panels take
            // the same from settings.ini's ui_theme / ui_accent (F10's Menu theme and Menu accent change them there too) and
            // LARP_THEME / LARP_ACCENT at the start, which are not set for the defaults (Dark, orange: the look before themes).
            list.Add(new Opt(Group.Advanced, "theme", "Theme", "dark",
                new string[] { "dark", "light", "contrast", "oled" },
                new string[] { "Dark", "Light", "High contrast", "OLED black" },
                "Appearance of the launcher and larp's in-game menus. Dark is the default. Light: light grey and white, its in-game panels a little darker and more opaque so they stay readable over bright scenes. High contrast: Windows' High Contrast colours here when that is on, else black, white and yellow, as in the game. OLED black: pure black backgrounds. Changes at once; F10's Menu theme changes it in the game.")
                { Ini = "ui_theme", Env = "LARP_THEME", Sets = new string[] { null, "light", "contrast", "oled" },
                  Notes = new string[] { "The look of 1.3.", "Light grey and white.", "Black, white and yellow (Windows' colours with its High Contrast on).", "Pure black backgrounds." } });
            list.Add(new Opt(Group.Advanced, "accent", "Accent colour", "orange",
                new string[] { "orange", "blue", "green", "purple", "red", "pink" },
                new string[] { "Orange", "Blue", "Green", "Purple", "Red", "Pink" },
                "Appearance of the launcher and larp's in-game menus: the colour of Play, the page shown and the keyboard's focus here, and of the selected row and the line on top in the game's panels. High contrast always uses yellow. Changes at once; F10's Menu accent changes it in the game.")
                { Ini = "ui_accent", Env = "LARP_ACCENT", Sets = new string[] { null, "blue", "green", "purple", "red", "pink" } });
            // Only where larp would find the preview runtime and the 6.10 shaders (never in the tester package).
            if (PosFetch.Present(LarpExe()))
                list.Add(new Opt(Group.Advanced, "posfetch", "RT position fetch", "off",
                    new string[] { "off", "on" },
                    new string[] { "Off", "On" },
                    "Ray tracing reads hit positions from the card's structures: +~3 fps on RTX 50 (preview feature; dev only). Needs the Agility 1.722.0-preview runtime, the 6.10 replacement shaders and Windows Developer Mode.")
                    { Env = "LARP_RT_POSITION_FETCH", Sets = new string[] { null, "1" }, Disabled = PosFetch.DeveloperMode() ? null : "needs Windows Developer Mode" });
            PortedRows.Add(list, f10);
            Opt[] rows = list.ToArray();
            SetQualityNames(rows, true);
            Greyed(rows);
            return rows;
        }

        // The rows that do nothing in some combinations of the others, greyed out then with the reason (Opt.Idle, 1.4).
        // A row of another branch (the frame rate cap with pacing) sets its own here.
        public static void Greyed(Opt[] all)
        {
            Action<string, Func<Store, string>> when = delegate(string key, Func<Store, string> why) { Opt o = Array.Find(all, x => x.Key == key); if (o != null) o.Idle = why; };
            when("rr", Idle.NeedsDlss(all));
            when("rr_model", Idle.NeedsRr(all));
            when("sharpen_mode", Idle.NeedsDlss(all));
            when("upscaler_mode", Idle.NeedsUpscaler(all));
            when("taa_scale", Idle.NeedsUpscalerOff(all));
            when("hdr_tonemap", Idle.NeedsHdr(all));
            when("hud_placement", Idle.NeedsWide(all));
            when("hud_scale", Idle.NeedsWide(all));
            when("framegen_by", Idle.NeedsFrameGen(all));
            when("fg_backend", Idle.NeedsDlssFrameGen(all));
            when("mouse_confine", Idle.NeedsMouse(all));
            when("mouse_sens", Idle.NeedsMouse(all));
            when("aim_sens", Idle.NeedsMouse(all));
            when("fps", Idle.NeedsCap(all));
            when("vehicle_auto_center", Idle.NeedsMouse(all));
            when("accent", s => Settings.Value(s, all, "theme") == "contrast" ? "the Theme is High contrast, which uses yellow (or Windows' colours)." : null);
        }

        public static Opt[] In(Opt[] opts, Group group) { return Array.FindAll(opts, o => o.Group == group); }

        // The Controls page's mode (the "controls" row): Keyboard & Mouse ("kbm", the default) or Controller ("pad").
        public const string PadMode = "pad";

        // Whether the mode is Controller.
        public static bool PadOnly(Store s) { return s.Get("controls", "") == PadMode; }

        // Whether row `o` is shown in the mode picked: Group.Keyboard's rows with Keyboard & Mouse, a row of Mode "pad"
        // with Controller, the others (Play with, Button prompts) in either.
        public static bool ShownIn(Opt o, Store s)
        {
            bool pad = PadOnly(s);
            if (o.Group == Group.Keyboard) return !pad;
            return o.Mode == null || o.Mode == (pad ? PadMode : "kbm");
        }

        // A new install's mode from what its first start found (`pads` controllers connected): Controller with one.
        public static string FirstMode(int pads) { return pads > 0 ? PadMode : "kbm"; }

        // Whether Further switches give the developer override (DEV=1 or LARP_DEV=1, a switch word that is on, as
        // larp-core switch.rs reads it): larp.exe then lets the test switches known to break the game take effect
        // (larp-core sense.rs BREAKING). No setting and no row here depends on it (the rework, owner 12-15).
        public static bool Dev(Store s)
        {
            return FurtherOn(s, "LARP_DEV") == true;
        }

        // Whether Further switches turn the switch `name` on (NAME= or LARP_NAME=, the last item of it wins), as
        // larp-core switch.rs reads its value; null when they don't name it.
        public static bool? FurtherOn(Store s, string name)
        {
            string full = Switches.Full(name);
            bool? on = null;
            foreach (string item in ExtraItems(s.Get("extra", "")))
            {
                int eq = item.IndexOf('=');
                if (Switches.Full(item.Substring(0, eq)) == full) on = WordOn(item.Substring(eq + 1));
            }
            return on;
        }

        // Whether the Resolution rows offer the ExtraSizes: LARP_EXTRA_RESOLUTIONS in Further switches
        // (EXTRA_RESOLUTIONS=1 or LARP_EXTRA_RESOLUTIONS=1; =0 there turns it off), else in the environment the launcher
        // was started with (`inherited`; null: read it). Read when the launcher starts: a change shows once it is
        // opened again. Play gives it to the game either way (Environment_), so F10 lists the same sizes.
        public static bool ExtraResolutions(Store s, string inherited = null)
        {
            return FurtherOn(s, ExtraResolutionsSwitch) ?? WordOn(inherited ?? Environment.GetEnvironmentVariable(ExtraResolutionsSwitch));
        }

        // Whether the switch `name` of a run's variables is on, as larp-core switch.rs reads it (unset, 0, off, false,
        // no or empty: off).
        public static bool SwitchOn(Dictionary<string, string> env, string name)
        {
            string v;
            return env.TryGetValue(name, out v) && WordOn(v);
        }

        // A switch's value as larp-core switch.rs reads it: null, empty, 0, off, false or no is off, any other on.
        public static bool WordOn(string value)
        {
            if (value == null) return false;
            string v = value.Trim().ToLowerInvariant();
            return !(v == "" || v == "0" || v == "off" || v == "false" || v == "no");
        }

        // Further switches' text `extra` with the developer override on (one DEV=1 line at the end) or off: every
        // DEV / LARP_DEV item taken out, whatever its value; the other lines and items kept as they were. The
        // Developer mode box writes through this, so Further switches stay the one place it is kept (Dev reads it).
        public static string WithDev(string extra, bool on)
        {
            List<string> lines = new List<string>();
            foreach (string raw in (extra ?? "").Replace("\r", "").Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length == 0 || line.StartsWith("#") || line.IndexOf('=') <= 0) { if (raw.Length > 0) lines.Add(raw); continue; }
                string[] words = line.Split(new char[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                bool each = words.Length > 1;
                foreach (string w in words) if (w.IndexOf('=') <= 0) { each = false; break; }
                if (!each) { if (!IsDevItem(line)) lines.Add(raw); continue; }
                List<string> kept = new List<string>();
                foreach (string w in words) if (!IsDevItem(w)) kept.Add(w);
                if (kept.Count == words.Length) lines.Add(raw);
                else if (kept.Count > 0) lines.Add(string.Join(" ", kept.ToArray()));
            }
            if (on) lines.Add("DEV=1");
            return string.Join("\n", lines.ToArray());
        }

        static bool IsDevItem(string item)
        {
            string name = item.Substring(0, item.IndexOf('=')).Trim().ToUpperInvariant();
            return name == "DEV" || name == "LARP_DEV";
        }

        // Whether ticking or unticking the Developer mode box (from `was` to `now`) asks first: only turning it on.
        public static bool DevWarns(bool was, bool now) { return now && !was; }

        public const string DevWarning = "Developer mode lets test switches typed into Further switches take effect that are known to break the picture or crash the game. Every setting can be chosen without it. Use it only for testing. Bug reports from Developer mode may not be looked at. Turn it on?";

        // The value of the row `key` (null: this PC has no such row).
        // Frame generation's help, before the line about this card (Coherent.Notes) and F10's.
        public const string FrameGenHint = "Pictures generated between the game's frames: smoother, not more responsive. Works with DLSS, FSR or Upscaler off (then from the game's own anti-aliasing, TAA). As many as the generator makes on the card: DLSS 4x on RTX 50; 2x on RTX 40, 4x with the MFG Unlocker; 2x on RTX 20/30 with the MFG Unlocker; FSR 2x and MVFG 4x on any card. A larger request gives what it can. On a base of about 30 fps the pictures come unevenly: Frame pacing at Smooth evens them out. The generator and its backend are below.";

        // The Frame rate cap row is used with Frame pacing at Cap, and at Smooth for caps other than 60 (1.5): its why while it is greyed out.
        public const string FpsNeedsCap = "Only with Frame pacing at Cap or Smooth: Off (the default) has no frame-rate cap, the game runs as fast as it can. The value is kept for Cap and Smooth. In Smooth, caps other than 60 are kept; use Cap for a 60 cap.";

        // The Frame rate cap row greyed out while Frame pacing is Off (Opt.Idle, Idle.NeedsCap: the window's one rule
        // for rows that do nothing), offered with Cap. settings.ini still gets its value (larp uses it only with
        // frame_pacing = cap).
        public static string Paced(Opt[] opts, Store s)
        {
            Opt fps = Array.Find(opts, o => o.Key == "fps");
            return fps == null || fps.Idle == null ? null : fps.Idle(s);
        }

        public static string Value(Store s, Opt[] opts, string key)
        {
            Opt o = Array.Find(opts, x => x.Key == key);
            return o == null ? null : o.Of(s);
        }

        // larp.exe beside this program, or in a bin folder beside it (null: none).
        public static string LarpExe()
        {
            string here = Path.GetDirectoryName(Application.ExecutablePath);
            foreach (string p in new string[] { Path.Combine(here, "larp.exe"), Path.Combine(here, Path.Combine("bin", "larp.exe")) })
                if (File.Exists(p)) return p;
            return null;
        }

        // The install's folder: the folder above larp.exe's bin folder, else larp.exe's own folder. Its data\ (saves and
        // settings.ini; made at the first start, never in the package) and cache\ are the default folders again (owner
        // 12-12: "data folder back in the install folder"; 1.4.0 kept them in UserDir).
        public static string Root(string larp)
        {
            string dir = Path.GetDirectoryName(larp);
            return string.Equals(Path.GetFileName(dir), "bin", StringComparison.OrdinalIgnoreCase) ? Path.GetDirectoryName(dir) : dir;
        }

        // The "bindings" setting (Folders > Mouse and keys): not set (or an older launcher's "controls.ini" or "simple") is
        // the bindings.ini beside larp.exe, larp's default since 1.4 (larp-frontier's mouse and keyboard); anything else a
        // bindings.ini the player picked.
        public static string ShippedBindings(string larp) { return KeyBindings.PathFor(larp); }

        static bool OwnBindings(string set) { return set.Length > 0 && set != "controls.ini" && set != "simple"; }

        // Whether the file is an older version's key file (1.3's controls.ini: a [section] line, or "keys | how" values).
        // larp does not read that layout as a bindings.ini, and turned mouse and keyboard off for it (#414).
        public static bool OldKeyLayout(string path)
        {
            try
            {
                foreach (string raw in File.ReadAllLines(path))
                {
                    string line = raw.Split(';', '#')[0].Trim();
                    int eq = line.IndexOf('=');
                    if ((line.StartsWith("[") && line.EndsWith("]")) || (eq >= 0 && line.IndexOf('|', eq) >= 0)) return true;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return false;
        }

        // What the player is told when the picked Mouse and keys file is of an older version's layout (#414): larp would
        // turn mouse and keyboard off for it, so a run is given the default bindings.ini beside larp.exe instead.
        public const string OldBindingsSaid = "Your mouse and keys file is from an older version; using the default. Settings > Game & Folders > Mouse and keys to pick another.";

        // The stored "bindings" choice when it is an older version's key file that is there, else null.
        public static string OldBindingsPicked(Store s)
        {
            string set = s.Get("bindings", "");
            return OwnBindings(set) && File.Exists(set) && OldKeyLayout(set) ? set : null;
        }

        // A picked bindings.ini a run can be given: it is there and not of an older layout.
        public static bool PickedBindings(string set) { return OwnBindings(set) && File.Exists(set) && !OldKeyLayout(set); }

        // The bindings.ini a run is given (LARP_MNK_BINDINGS), or null with mouse and keyboard off or no file there: a
        // picked file that is there, else the one beside larp.exe.
        public static string BindingsFile(Store s, Opt[] opts, string larp)
        {
            if (Value(s, opts, "mnk") == "off") return null;
            string set = s.Get("bindings", "");
            if (PickedBindings(set)) return set;
            return File.Exists(ShippedBindings(larp)) ? ShippedBindings(larp) : null;
        }

        // What the Folders page's Mouse and keys row says.
        public static string BindingsShown(Store s, Opt[] opts, string larp)
        {
            string set = s.Get("bindings", "");
            if (PickedBindings(set)) return set;
            return "(default: bindings.ini beside larp.exe)" + (larp == null ? "" : " " + ShippedBindings(larp));
        }

        // MenuMouse = off in bindings.ini: no pointer in the game's menus and on the map (keys only there).
        public static bool MenuMouseOff(string bindings)
        {
            try
            {
                foreach (string line in File.ReadAllLines(bindings))
                {
                    string t = line.Split('#')[0].Trim();
                    int eq = t.IndexOf('=');
                    if (eq > 0 && t.Substring(0, eq).Trim().Equals("MenuMouse", StringComparison.OrdinalIgnoreCase))
                        return Array.IndexOf(new string[] { "0", "off", "false", "no" }, t.Substring(eq + 1).Trim().ToLowerInvariant()) >= 0;
                }
            }
            catch (IOException) { }
            return false;
        }

        // What a game folder lacks beside the game's .exe `exe` (after hawttawtyprincess's launcher 1.0.6/1.0.7 setup
        // checks): "" when it looks whole. shaders.rpf is the file every copy of the game has beside its .exe.
        public static string MissingGameFiles(string exe)
        {
            string dir = Path.GetDirectoryName(exe);
            return dir != null && File.Exists(Path.Combine(dir, "shaders.rpf")) ? "" : "shaders.rpf";
        }

        // The title whose settings.ini the launcher reads and writes (its data folder's subfolder).
        public const string TitleId = "7952987A";

        // The user folder: %LOCALAPPDATA%\dilih-stable (larp-core's USER_DIR), shared by every install and version. It holds
        // the save backups and save sets (Saves), and the launcher's own folder is in it (Store.Dir). 1.4.0 kept cache\ and
        // data\ here too; since the owner's 12-12 decision they are the install's (Default), and one left here from 1.4.0 is
        // used until the start's question moves it or keeps it (Relocate). DILIH_STABLE_HOME puts it elsewhere (the tests).
        public static string UserDir()
        {
            string set = Environment.GetEnvironmentVariable("DILIH_STABLE_HOME");
            return !string.IsNullOrEmpty(set) ? set : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "dilih-stable");
        }

        // This install's folder (Root of the larp.exe beside the launcher, else the launcher's own folder).
        public static string Install() { return CarryOver.Here(); }

        // The data folder a run is given (LARP_DATA_DIR): the one chosen on Game & Folders, else the install's data\
        // (Default).
        public static string DataDir(Store s) { return Folder(s, "data_dir", DataDefault()); }
        public static string DataDir(Store s, string larp) { return Folder(s, "data_dir", Default(Root(larp), "data")); }
        public static string DataDefault() { return Default(Install(), "data"); }

        // The cache folder a run is given (LARP_CACHE_DIR): the one chosen on Game & Folders, else the install's cache\.
        public static string CacheDir(Store s, string larp) { return Folder(s, "cache_dir", CacheDefault(Root(larp))); }
        public static string CacheDefault(string root) { return Default(root, "cache"); }

        // The default folder `name` (data or cache) of the install `root`: root\name, as larp's own default (larp-core
        // config.rs), except while it has none and the user folder's (1.4.0's) has: that one, until the start's question
        // moves it here or keeps it (Relocate.Back). "Has": for data its saves (every install has the package's
        // settings.ini), for the cache any file.
        public static string Default(string root, string name)
        {
            string here = Path.Combine(root, name), old = Path.Combine(UserDir(), name);
            return !Relocate.Has(here, name) && Relocate.Has(old, name) ? old : here;
        }

        // The package's BUILD.txt: in bin\ beside larp.exe (1.4), else beside the launcher (the layout before).
        public static string BuildTxt(string larp)
        {
            string here = Path.GetDirectoryName(Application.ExecutablePath);
            foreach (string p in new string[] { larp == null ? null : Path.Combine(Path.GetDirectoryName(larp), "BUILD.txt"), larp == null ? null : Path.Combine(Root(larp), "BUILD.txt"),
                Path.Combine(Path.Combine(here, "bin"), "BUILD.txt"), Path.Combine(here, "BUILD.txt") })
                if (p != null && File.Exists(p)) return p;
            return Path.Combine(here, "BUILD.txt");
        }

        // A folder chosen in the launcher, if it is still there, else `otherwise`.
        public static string Folder(Store s, string key, string otherwise)
        {
            string dir = s.Get(key, "");
            return dir.Length > 0 && Directory.Exists(dir) ? dir : otherwise;
        }

        // The game's settings.ini: in its title's folder (its title id) of the data folder.
        // shortcut: the title id is written here, not read from the game's MicrosoftGame.config; read it when dilih-stable runs a second game.
        public static string IniFile(Store s, string larp)
        {
            return Path.Combine(Path.Combine(larp == null ? DataDir(s) : DataDir(s, larp), TitleId), "settings.ini");
        }

        // settings.ini's values into the rows that have a key there (what the F10 menu saved). A value the
        // row's list does not have ("default", a number typed by hand) leaves the row as it is. Every row has every
        // value F10 offers for its key (the launcher tests check), so a value chosen in F10 always shows here.
        // shortcut: `default` (F10's Y) is replaced by the row's value at the next Play; give the rows a default entry to keep it.
        public static void Pull(Store s, Opt[] opts, string ini) { Pull(s, opts, ini, true); }

        // `write` false (--print-env, Nipeno's launcher 1.3.4 PR): the file is read only, never written.
        public static void Pull(Store s, Opt[] opts, string ini, bool write)
        {
            Dictionary<string, string> file = GameIni.Read(ini);
            CarryHapticsOn(s, file, write ? ini : null);
            DropClarity(s, file, write ? ini : null);
            CarryPacingOff(s, file, write ? ini : null);
            // Once, after a launcher that gave these rows as variables (which fixed them in the F10 menu, so
            // the file never had them): what was chosen there stays, spelled as settings.ini spells it.
            bool first = s.Get("synced", "") != "1";
            if (first)
            {
                string[] old = { "upscaler_mode", "0.6666667", "quality", "upscaler_mode", "0.58", "balanced", "upscaler_mode", "0.5", "performance",
                    "upscaler_mode", "0.3333333", "ultra performance", "textures", "0", "full", "textures", "1", "1 level down", "textures", "2", "2 levels down",
                    "framegen", "dlss-2x", "2x", "framegen", "dlss-3x", "3x", "framegen", "dlss-4x", "4x", "framegen", "fsr-2x", "2x" };
                if (s.Get("framegen", "").IndexOf('-') > 0) s.Set("framegen_by", s.Get("framegen", "").Split('-')[0]);
                for (int n = 0; n < old.Length; n += 3)
                    if (s.Get(old[n], "") == old[n + 1]) s.Set(old[n], old[n + 2]);
                s.Set("synced", "1");
            }
            // Ray Reconstruction (a row of its own since 1.2.3): a store's or the file's dlss-rr is DLSS with it on.
            if (s.Get("upscaler", "") == "dlss-rr") { s.Set("upscaler", "dlss"); s.Set("rr", "on"); }
            string upscaler;
            if (file.TryGetValue("upscaler", out upscaler) && (upscaler == "dlss-rr" || upscaler == "dlss"))
            {
                s.Set("rr", upscaler == "dlss-rr" ? "on" : "off");
                file["upscaler"] = "dlss";
            }
            foreach (Opt o in opts)
            {
                string v;
                if (o.Ini == null || !file.TryGetValue(o.Ini, out v) || !o.Has(v)) continue;
                if (first && o.Has(s.Get(o.Key, ""))) continue;
                s.Set(o.Key, v);
            }
            // A key written only when picked (Unwritten): none in the file, or default (F10's Y), is the default.
            foreach (Opt o in opts)
            {
                string v;
                if (o.Ini == null || Array.IndexOf(Unwritten, o.Ini) < 0 || (file.TryGetValue(o.Ini, out v) && o.Has(v))) continue;
                if (first && o.Has(s.Get(o.Key, ""))) continue;
                s.Set(o.Key, o.Otherwise);
            }
            // A row over several keys: the value whose texts the file holds (a key it lacks is default), else custom.
            foreach (Opt o in opts)
            {
                if (o.Inis == null) continue;
                int at = Array.FindIndex(o.Presets, p => p != null && Array.TrueForAll(o.Inis, k => (file.ContainsKey(k) ? file[k] : "default") == p[Array.IndexOf(o.Inis, k)]));
                s.Set(o.Key, at < 0 ? "custom" : o.Values[at]);
            }
        }

        // Once (1.3): Haptics are on by default since 1.3, and earlier launchers wrote their default, off, into
        // settings.ini at every Play; that off becomes on, in the file too (so a later read does not take it
        // back). Turned off again afterwards, it stays off.
        public static void CarryHapticsOn(Store s, Dictionary<string, string> file, string ini)
        {
            if (s.Get("haptics_on_13", "") == "1") return;
            string haptics;
            if (file.TryGetValue("ds_haptics", out haptics) && haptics == "off")
            {
                file["ds_haptics"] = "on";
                if (ini != null) GameIni.Write(ini, new Dictionary<string, string> { { "ds_haptics", "on" } });
            }
            if (s.Get("ds_haptics", "") == "off") s.Set("ds_haptics", "on");
            s.Set("haptics_on_13", "1");
        }

        // Once: the RT denoiser clarity setting is gone, the game's own denoisers are always used. Its
        // line is taken out of settings.ini with its comment (no other key is touched), with a launcher.log line.
        // After that the file is left alone. `ini` null (--print-env): nothing written, logged or remembered.
        public static void DropClarity(Store s, Dictionary<string, string> file, string ini)
        {
            if (ini == null || s.Get("clarity_removed", "") == "1") return;
            file.Remove("rt_clarity");
            if (GameIni.Drop(ini, "rt_clarity"))
                Store.Note("RT denoiser clarity was removed: the game's own denoisers are always used (rt_clarity taken out of settings.ini)");
            s.Set("clarity_removed", "1");
        }

        // Once (1.4.1): Frame pacing is off by default since 1.4.1, and 1.4 wrote its default, smooth, into
        // launcher.ini and settings.ini; that smooth becomes off, in the file too, with a launcher.log line, as
        // CarryHapticsOn. Cap (never a default, so the player's) is left alone; smooth set again afterwards stays.
        public static void CarryPacingOff(Store s, Dictionary<string, string> file, string ini)
        {
            if (s.Get("pacing_off_141", "") == "1") return;
            bool changed = false;
            string pacing;
            if (file.TryGetValue("frame_pacing", out pacing) && pacing == "smooth")
            {
                file["frame_pacing"] = "off";
                if (ini != null) GameIni.Write(ini, new Dictionary<string, string> { { "frame_pacing", "off" } });
                changed = true;
            }
            if (s.Get("pacing", "") == "smooth") { s.Set("pacing", "off"); changed = true; }
            if (changed && ini != null)
                Store.Note("Frame pacing set to Off, the new default; Smooth and Cap are still in Settings > Upscaling & Frame generation and F10 > Display");
            s.Set("pacing_off_141", "1");
        }

        // settings.ini's keys the launcher writes only when they are not at their default (1.4's themes, Dark and orange;
        // the game's language, auto: a player who picks nothing gets no new lines). Pull reads a file without them, or
        // with default, as the default.
        public static readonly string[] Unwritten = { "ui_theme", "ui_accent", "game_language" };

        // The rows that have a key in settings.ini, written there. Returns why it could not be written (null: it was).
        public static string Push(Store s, Opt[] opts, string ini)
        {
            Dictionary<string, string> set = new Dictionary<string, string>();
            foreach (Opt o in opts) if (o.Ini != null) set[o.Ini] = o.Of(s);
            if (set.ContainsKey("upscaler") && set["upscaler"] == "dlss" && Value(s, opts, "rr") == "on") set["upscaler"] = "dlss-rr";
            // The themes and the game's language (1.4) only when picked: at their defaults nothing is written, and a
            // picked one is taken out.
            foreach (Opt o in opts) if (o.Ini != null && Array.IndexOf(Unwritten, o.Ini) >= 0 && o.Of(s) == o.Otherwise) set[o.Ini] = null;
            // A row over several keys: each key's text for the row's value. "default" is not written for a key
            // the file does not hold; custom writes nothing.
            Dictionary<string, string> file = GameIni.Read(ini);
            foreach (Opt o in opts)
            {
                string[] texts = o.Inis == null ? null : o.Presets[Array.IndexOf(o.Values, o.Of(s))];
                for (int k = 0; texts != null && k < texts.Length; k++)
                    if (texts[k] != "default" || file.ContainsKey(o.Inis[k])) set[o.Inis[k]] = texts[k];
            }
            return GameIni.Write(ini, set);
        }

        // The folder to show for a log path: the path's own folder if it is a file, else the path, made if missing.
        public static string LogFolder(string path)
        {
            if (File.Exists(path)) return Path.GetDirectoryName(path);
            Directory.CreateDirectory(path);
            return path;
        }

        // larp.exe's arguments for a run.
        public static string Arguments(Store s, Opt[] opts)
        {
            return "run \"" + s.Get("game_exe", "") + "\" --console " + Value(s, opts, "console") + " --execute" + (Value(s, opts, "intro") == "play" ? "" : " -- -skipToIIS");
        }

        // The variables of a run: the folders, the rows that have a variable, then Further switches (which win).
        public static Dictionary<string, string> Environment_(Store s, Opt[] opts, string larp)
        {
            Dictionary<string, string> env = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            string bin = Path.GetDirectoryName(larp);
            env["LARP_CACHE_DIR"] = CacheDir(s, larp);
            env["LARP_DATA_DIR"] = DataDir(s, larp);
            // The F10 menu's About page: this version, and its "open the log folder".
            env["LARP_VERSION"] = Assembly.GetExecutingAssembly().GetName().Version.ToString(3);
            env["LARP_LOG_DIR"] = Store.LogDir;
            // NVIDIA's and AMD's runtime files, never shipped in the repository: in dlss\ and fsr\ beside larp.exe.
            if (Directory.Exists(Path.Combine(bin, "dlss"))) env["LARP_DLSS_PATH"] = Path.Combine(bin, "dlss");
            if (Directory.Exists(Path.Combine(bin, "fsr"))) env["LARP_FSR_PATH"] = Path.Combine(bin, "fsr");
            string streamline = Folder(s, "streamline_dir", "");
            if (streamline.Length > 0) env["LARP_STREAMLINE_DIR"] = streamline;
            // Controller (the Controls page's mode): no bindings.ini and none of the keyboard and mouse rows' variables
            // (LARP_CONTROLS=pad keeps the keyboard and the mouse out of the game).
            bool padOnly = PadOnly(s);
            // Keyboard & Mouse (larp-frontier's launch.ps1): native, from bindings.ini; the map's mouse unless the file
            // says MenuMouse = off. The menus' hover pointer (LARP_MENU_POINTER=hover) is no longer set (1.4.1: players
            // crashed opening the pause menu, Options or F10 with it); a player opts in with it in Further switches.
            string bindings = padOnly ? null : BindingsFile(s, opts, larp);
            if (bindings != null)
            {
                env["LARP_MNK"] = "1";
                env["LARP_MNK_BINDINGS"] = bindings;
                env["LARP_NATIVE_INPUT"] = "1";
                env["LARP_NATIVE_BINDINGS"] = bindings;
                if (MenuMouseOff(bindings)) env["LARP_MAP_MOUSE"] = "0";
            }
            foreach (Opt o in opts)
            {
                if (o.Env == null || o.Disabled != null || (padOnly && o.Group == Group.Keyboard)) continue;
                string v = o.Of(s);
                if (o.Sets != null) v = o.Sets[Array.IndexOf(o.Values, v)];
                if (v != null) env[o.Env] = v;
            }
            // Owned add-ons: the store ids the game is told the player owns (larp's xstore.rs).
            string unused, owned = OwnedIds(s.Get("owned_addons", ""), out unused);
            if (owned.Length > 0) env["LARP_OWNED"] = owned;
            // Play gives larp.exe none of the LARP_ variables the launcher was started with (Shell.cs Start): the extra
            // resolutions' switch is the one carried over, so F10 offers the sizes the launcher's rows do.
            if (WordOn(Environment.GetEnvironmentVariable(ExtraResolutionsSwitch))) env[ExtraResolutionsSwitch] = "1";
            // Borderless fullscreen: larp makes its own window borderless at its start (the launcher's Alt+Enter, Shell.cs,
            // missed a window that came late or without the focus, #415; it is no longer sent). Further switches below
            // can still say otherwise: the player's LARP_DISPLAY_MODE wins.
            if (Value(s, opts, "window") == "borderless") env["LARP_DISPLAY_MODE"] = "borderless";
            foreach (string item in ExtraItems(s.Get("extra", "")))
            {
                int eq = item.IndexOf('=');
                string name = item.Substring(0, eq).Trim().ToUpperInvariant();
                if (!name.StartsWith("LARP_")) name = "LARP_" + name;
                env[name] = item.Substring(eq + 1).Trim();
            }
            // VISE off (LARP_VISE=0): its own xinput1_4.dll proxy, if one was put beside larp.exe
            // by hand, starts it before larp.exe can say no.
            if (!SwitchOn(env, "LARP_VISE")) env["VISE_DISABLE_BOOTSTRAP"] = "1";
            return env;
        }

        // The Owned add-ons row's text as larp takes it: store ids (12 letters and digits) upper-cased, each once,
        // commas between; `dropped` the words that are not store ids ("" for none).
        public static string OwnedIds(string text, out string dropped)
        {
            List<string> ids = new List<string>(), bad = new List<string>();
            foreach (string word in (text ?? "").Split(new char[] { ',', ';', ' ', '\t', '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries))
            {
                string id = word.ToUpperInvariant();
                bool ok = id.Length == 12;
                foreach (char c in id) ok &= (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
                if (!ok) bad.Add(word);
                else if (!ids.Contains(id)) ids.Add(id);
            }
            dropped = string.Join(", ", bad.ToArray());
            return string.Join(",", ids.ToArray());
        }

        // Further switches: one NAME=value a line, or several on one line separated by spaces
        // ("LARP_A=0 LARP_B=0" was read as one value in 1.2) when every word of it is NAME=value;
        // a line with a value holding spaces (a folder) stays one switch.
        public static List<string> ExtraItems(string text)
        {
            List<string> items = new List<string>();
            foreach (string raw in text.Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length == 0 || line.StartsWith("#") || line.IndexOf('=') <= 0) continue;
                string[] words = line.Split(new char[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                bool each = words.Length > 1;
                foreach (string w in words) if (w.IndexOf('=') <= 0) { each = false; break; }
                if (each) items.AddRange(words); else items.Add(line);
            }
            return items;
        }

        // What Play would do, as text (dilih-stable.exe --print-env): nothing is started or written.
        public static string Describe(Store s, Opt[] opts, string larp)
        {
            Pull(s, opts, IniFile(s, larp), false);
            StringBuilder b = new StringBuilder();
            b.AppendLine("> \"" + larp + "\" " + Arguments(s, opts));
            List<string> lines = new List<string>();
            foreach (KeyValuePair<string, string> p in Environment_(s, opts, larp)) lines.Add(p.Key + "=" + p.Value);
            lines.Sort(StringComparer.Ordinal);
            foreach (string l in lines) b.AppendLine(l);
            b.AppendLine("# " + IniFile(s, larp));
            foreach (Opt o in opts) if (o.Ini != null) b.AppendLine(o.Ini + " = " + o.Of(s));
            foreach (Opt o in opts)
                if (o.Inis != null) b.AppendLine(string.Join(", ", o.Inis) + " = " + (o.Presets[Array.IndexOf(o.Values, o.Of(s))] == null ? "(left alone)" : string.Join(", ", o.Presets[Array.IndexOf(o.Values, o.Of(s))])));
            b.AppendLine("# the launcher's own");
            foreach (Opt o in opts) if (o.Ini == null && o.Env == null) b.AppendLine(o.Key + " = " + o.Of(s));
            return b.ToString();
        }
    }

    // Rows that contradict each other, or need a card this PC does not have: said, never changed (the rework, owner
    // 12-15; "safe settings", owner 2026-12-07, put them right before they were written). larp.exe falls back where
    // the card cannot run a choice (crates\larp-hle\src\settings\coherent.rs, larp-gpu's fallbacks); here the rows'
    // notes say what this card runs.
    static class Coherent
    {
        // A card named `card` (null: none found, left as chosen) runs DLSS and Ray Reconstruction: an RTX card, as
        // Recommended and Low-end tell it.
        public static bool Dlss(string card)
        {
            return card == null || card.IndexOf("RTX", StringComparison.OrdinalIgnoreCase) >= 0;
        }

        // ... and DLSS frame generation without the MFG Unlocker (DLSS, Skodar): an RTX 40/50 card, GeForce RTX 4050-5090
        // (laptops too) or a workstation "Ada" or "Blackwell" one; not Quadro RTX 4000-8000 (Turing) nor RTX A4000
        // (Ampere). larp.exe asks NVIDIA's NGX (and Streamline, for Skodar); the launcher has the name only.
        public static bool DlssFg(string card)
        {
            return card == null || Dlss(card) && System.Text.RegularExpressions.Regex.IsMatch(card, @"RTX\s*[45]0[5-9]0|\bAda\b|Blackwell");
        }

        // The card's family for frame generation, by its name: "50" (RTX 50, Blackwell), "40" (RTX 40, Ada), "20/30"
        // (another RTX card: RTX 20/30, Quadro RTX, RTX A), "" (no RTX card: GTX, AMD, Intel); null: no card found.
        public static string Family(string card)
        {
            if (card == null) return null;
            if (!Dlss(card)) return "";
            if (System.Text.RegularExpressions.Regex.IsMatch(card, @"RTX\s*50[5-9]0|Blackwell")) return "50";
            return DlssFg(card) ? "40" : "20/30";
        }

        // The most DLSS frame generation makes on a card of `family` (Family), with the MFG Unlocker on and installed
        // (`unlocker`) or not, as frames shown for each of the game's (4: 4x; 0: none); the owner's rule for 1.4: RTX 50
        // 4x; RTX 40 2x, 4x with the unlocker; RTX 20/30 2x with the unlocker, none without; no RTX card none. larp.exe
        // goes by what NGX and Streamline say; this is the launcher's guess for its notes.
        public static int DlssMost(string family, bool unlocker)
        {
            if (family == "50") return 4;
            if (family == "40") return unlocker ? 4 : 2;
            if (family == "20/30") return unlocker ? 2 : 0;
            return family == null ? 4 : 0;
        }

        // The Frame generator list's notes as the rows give them (no card found); Notes puts this card's in their place.
        public const string AutoNote = "Skodar where the card runs it, else DLSS, else FSR.";
        public const string DlssNote = "RTX 50: up to 4x; RTX 40: 2x, 4x with the MFG Unlocker; RTX 20/30: 2x with the MFG Unlocker.";
        public const string SkodarNote = "NVIDIA's DLSS frame generation through Streamline, which shows and paces the frames. RTX 40 and 50 cards; Streamline's files in the streamline folder. Taken at the next start.";
        // 3x and 4x on an RTX 40 card through the MFG Unlocker (#351: 4x hung an RTX 4080 every half hour).
        public const string Rtx40PastNote = "3x/4x on RTX 40 is unsupported by NVIDIA and can hang the card; 2x is the card's own maximum.";
        // 3x and 4x on a card under 10 GB: chosen freely, with this note.
        public const string SmallCardNote = "On a card under 10 GB this can fill the card's memory until the driver resets it; 2x is the safe choice.";

        // Skodar on RTX 20/30 through the player's own DLSS frame generation unlocker (LARP_FG_UNLOCKER in Further
        // switches; third party, not shipped): larp.exe tries it there and falls back to FSR where Streamline refuses.
        public const string FgUnlockerNote = "Skodar through your own DLSS frame generation unlocker (LARP_FG_UNLOCKER; third party, unsupported); FSR if Streamline still refuses the card.";

        // Whether Further switches ask for the player's DLSS frame generation unlocker (LARP_FG_UNLOCKER: 1, auto or a
        // file; any value that is on).
        public static bool FgUnlocker(Store s)
        {
            return Settings.FurtherOn(s, "LARP_FG_UNLOCKER") == true;
        }

        // The open lists' notes and frame generation's help for this card (`card`, `vram` GB; null, 0: not known) with
        // the MFG Unlocker on and installed (`unlocker`), and LARP_FG_UNLOCKER in Further switches (`fgUnlocker`): what
        // it cannot run says so, Automatic says what it gives, and a value that needs the unlocker says so in one line.
        // Called again when the unlocker changes. No row is changed (owner 12-15): with LARP_FG_UNLOCKER on an RTX 20/30
        // card the Frame generator stays as chosen and its notes say Skodar is tried there.
        public static void Notes(Opt[] opts, string card, double vram, bool unlocker, bool fgUnlocker = false)
        {
            Settings.SetQualityNames(opts, Dlss(card));
            Opt up = Array.Find(opts, o => o.Key == "upscaler"), rr = Array.Find(opts, o => o.Key == "rr"), by = Array.Find(opts, o => o.Key == "framegen_by");
            Opt fg = Array.Find(opts, o => o.Key == "framegen"), mfg = Array.Find(opts, o => o.Key == "mfg_unlocker");
            if (!Dlss(card))
            {
                up.Notes[Array.IndexOf(up.Values, "dlss")] = "RTX cards only: this card gets AMD FSR.";
                rr.Notes[Array.IndexOf(rr.Values, "on")] = "RTX cards only.";
            }
            string family = Family(card);
            int most = DlssMost(family, unlocker);
            bool small = vram > 0 && vram < 9.5;
            string auto = AutoNote, dlss = DlssNote, skodar = SkodarNote, here = null, needs = null;
            if (family == "50")
            {
                dlss = "Up to 4x on this card.";
                here = "DLSS up to 4x.";
            }
            else if (family == "40")
            {
                auto = unlocker ? "Skodar, up to 4x with the MFG Unlocker." : "Skodar, 2x; 3x and 4x with the MFG Unlocker.";
                dlss = unlocker ? "Up to 4x with the MFG Unlocker." : "2x on this card; 3x and 4x need the MFG Unlocker (or F10's RTX 40: DLSS 3x and 4x).";
                here = unlocker ? "DLSS up to 4x with the MFG Unlocker." : "DLSS 2x; 3x and 4x need the MFG Unlocker (or F10's RTX 40: DLSS 3x and 4x), else MVFG.";
                needs = unlocker ? null : "Unlocks DLSS 3x and 4x on this card.";
            }
            else if (family == "20/30")
            {
                auto = unlocker ? "DLSS through the MFG Unlocker, 2x (Streamline refuses Skodar on RTX 20/30; FSR if NVIDIA's driver says no)." : "FSR frame generation with DLSS upscaling (DLSS frame generation needs the MFG Unlocker on this card).";
                dlss = unlocker ? "2x at most on RTX 20/30, through the MFG Unlocker." : "Needs the MFG Unlocker on this card (then 2x at most); without it FSR generates.";
                // Skodar goes through Streamline, which checks the card itself: the MFG Unlocker has not reached it (#247).
                skodar = "Streamline checks the card itself and refuses RTX 20/30, with the MFG Unlocker too (#247): " + (unlocker ? "DLSS through the unlocker runs instead." : "FSR frame generation runs instead.");
                here = unlocker ? "DLSS 2x through the MFG Unlocker; 3x and 4x from MVFG." : "DLSS frame generation needs the MFG Unlocker on this card (2x); FSR 2x and MVFG up to 4x without it.";
                needs = "Unlocks DLSS frame generation (2x) on this card.";
                if (fgUnlocker)
                {
                    auto = FgUnlockerNote;
                    skodar = FgUnlockerNote;
                    here = "Skodar through your own unlocker (LARP_FG_UNLOCKER; third party, unsupported); FSR 2x if Streamline still refuses the card; MVFG up to 4x.";
                }
            }
            else if (family == "")
            {
                auto = "FSR frame generation.";
                dlss = "RTX cards only: this card gets FSR frame generation.";
                skodar = "RTX 40 and 50 cards only: this card gets FSR frame generation.";
                here = "FSR 2x, MVFG up to 4x.";
                needs = "Does nothing on this card: DLSS frame generation needs an NVIDIA RTX card.";
            }
            if (family == "50") needs = "Not needed on this card: DLSS makes up to 4x already.";
            by.Notes[Array.IndexOf(by.Values, "default")] = auto;
            by.Notes[Array.IndexOf(by.Values, "dlss")] = dlss;
            by.Notes[Array.IndexOf(by.Values, "skodar")] = skodar;
            if (mfg.Notes == null) mfg.Notes = new string[mfg.Values.Length];
            mfg.Notes[Array.IndexOf(mfg.Values, "on")] = needs;
            // 3x and 4x: from MVFG alone where DLSS stops at 2x (or has none). On a card under 10 GB they run as chosen
            // with a warning (3x and 4x filled 8 GB cards until the driver reset them; held to 2x until the rework).
            string tag = most >= 3 ? null : "MVFG";
            fg.Tags = tag == null ? null : new string[] { null, null, tag, tag };
            // DLSS 3x and 4x on RTX 40 come from the MFG Unlocker alone: NVIDIA's own most there is 2x (#351).
            string past = small ? SmallCardNote : family == "40" && unlocker ? Rtx40PastNote : null;
            if (fg.Notes == null) fg.Notes = new string[fg.Values.Length];
            fg.Notes[Array.IndexOf(fg.Values, "3x")] = past;
            fg.Notes[Array.IndexOf(fg.Values, "4x")] = past;
            if (small) here = (here ?? "") + (here == null ? "" : " ") + "Under 10 GB of card memory: 3x and 4x can fill it until the driver resets the card; 2x is the safe choice.";
            int f10 = fg.Hint.IndexOf(" Also in the game's F10 menu", StringComparison.Ordinal);
            string tail = f10 < 0 ? "" : fg.Hint.Substring(f10);
            fg.Hint = Settings.FrameGenHint + (here == null ? "" : " This card: " + here) + tail;
        }

        // What this card will run in place of what the rows of `s` ask, one sentence each ("" when it runs them as
        // asked). Nothing is changed (the rework, owner 12-15: "remove all settings blockers"; before it the rows
        // were rewritten): the choice stays in the row and in settings.ini, and larp.exe falls back by itself where
        // the card cannot run it (larp-gpu's dlss.rs and dlssfg.rs, one log line each).
        public static string Says(Store s, string card)
        {
            List<string> said = new List<string>();
            if (!Dlss(card) && s.Get("upscaler", "dlss") == "dlss") said.Add("DLSS needs an NVIDIA RTX card: on this card AMD FSR upscales in its place.");
            string by = s.Get("framegen_by", "");
            if (!Dlss(card) && (by == "dlss" || by == "skodar"))
                said.Add("DLSS frame generation needs an NVIDIA RTX card: on this card the Automatic generator's (FSR frame generation) runs in its place.");
            if (s.Get("rr", "") == "on" && s.Get("upscaler", "dlss") != "dlss") said.Add("Ray Reconstruction works only with NVIDIA DLSS: it does nothing with this upscaler.");
            return string.Join(" ", said.ToArray());
        }
    }

    static class Program
    {
        [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr value);

        [STAThread]
        static int Main(string[] args)
        {
            // What Play would start, for a look and for the tests: `dilih-stable.exe --print-env > file`
            // (a window program: its text shows only where the output is redirected).
            if (args.Length > 0 && args[0] == "--print-env")
            {
                string larp = Settings.LarpExe();
                if (larp == null)
                {
                    Console.WriteLine("# larp.exe is not beside this launcher: as if it were in bin\\ beside it");
                    larp = Path.Combine(Path.Combine(Path.GetDirectoryName(Application.ExecutablePath), "bin"), "larp.exe");
                }
                Store store = Store.Load();
                Console.Write(Settings.Describe(store, Settings.Options(Settings.ExtraResolutions(store)), larp));
                Console.WriteLine("# CPU build: " + CpuLevel.Choose(store, larp).Line);
                return 0;
            }
            // A System fix Windows allows administrators only (the System tab starts this as administrator, after the
            // player's yes): --fix hags,pagefile.
            if (args.Length > 1 && args[0] == "--fix") return SystemChecks.Elevated(args[1]);
            // Per-monitor DPI aware (1.4): the window follows the scaling of the display it is on (Windows 10 1703 and
            // later; else aware of the main display's, as before).
            bool perMonitor = false;
            try { perMonitor = SetProcessDpiAwarenessContext((IntPtr)(-4)); } catch (EntryPointNotFoundException) { }
            if (!perMonitor) Native.SetProcessDPIAware();
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            // Pictures of every tab for a look at the layout (--shots <folder>; LARP_LAUNCHER_DIR and the test DPI and
            // text variables pick the store and the scaling): drawn off-screen, never shown, nothing started.
            if (args.Length > 1 && args[0] == "--shots") return Shots.Take(args[1]);
            AdminRun.Remember();
            bool first;
            using (Mutex one = new Mutex(true, "LarpLauncher-3f9a", out first))
            {
                // Started by Update & Restart (--updated <old version>): the old launcher may still be closing, so its
                // hold on the mutex is waited for, 10 s at most (1.4 review: it said "running already").
                if (!first && args.Length > 0 && args[0] == "--updated")
                {
                    try { first = one.WaitOne(10000); }
                    catch (AbandonedMutexException) { first = true; }
                }
                if (!first)
                {
                    MessageBox.Show("The dilih-stable " + MainForm.Version + " launcher is running already.", "dilih-stable " + MainForm.Version, MessageBoxButtons.OK, MessageBoxIcon.Information);
                    return 0;
                }
                Application.Run(new MainForm());
            }
            return 0;
        }
    }
}
