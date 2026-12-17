// "Save a bug report" (owner, 1.3: one player log explains a bug, sent in one click): one zip on the Desktop with
// the newest larp log (and the one before it when it is from the last 24 h), precompile.log, the game's settings.ini and crashes.log,
// larp's newest crash dump of the last 24 h (1.5; the user name in it overwritten),
// the bindings.ini in use (the default or a picked one), launcher.ini, BUILD.txt and a system.txt (Windows, processor, RAM, card and
// driver, the NVIDIA shader heap's state, displays, versions). No saves, no cache, nothing of the game's folder, no file over 50 MB (said in
// system.txt). The Windows user name in the copied text becomes <user>. Nothing is uploaded. 1.4 (#350): a saves-tree.txt with
// the names under the saves folder beside the settings.ini sent, names only (SavesGuard.Tree).
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Forms;

namespace Larp
{
    static class BugReport
    {
        public const long MaxBytes = 50L << 20;
        public const string Help = "Makes one zip on your Desktop with your newest log, your settings and your PC's details \u2014 attach it to your bug report. No saves or game files.";

        // The logs to send: the newest larp-*.log, and the one before it when that one was written in the 24 h before `now`.
        public static List<string> Logs(string logDir, DateTime now)
        {
            List<string> logs = new List<string>(Directory.Exists(logDir) ? Directory.GetFiles(logDir, "larp-*.log") : new string[0]);
            logs.Sort((a, b) => File.GetLastWriteTime(b).CompareTo(File.GetLastWriteTime(a)));
            if (logs.Count > 1 && now - File.GetLastWriteTime(logs[1]) > TimeSpan.FromHours(24)) logs.RemoveRange(1, logs.Count - 1);
            if (logs.Count > 2) logs.RemoveRange(2, logs.Count - 2);
            return logs;
        }

        // The zip's files, (name in the zip, path), those that are there: the logs, then the settings files (null paths skipped).
        public static List<KeyValuePair<string, string>> Files(string logDir, DateTime now, params string[] others)
        {
            List<KeyValuePair<string, string>> files = new List<KeyValuePair<string, string>>();
            foreach (string log in Logs(logDir, now)) files.Add(new KeyValuePair<string, string>(Path.GetFileName(log), log));
            foreach (string p in others)
                if (!string.IsNullOrEmpty(p) && File.Exists(p) && !files.Exists(f => f.Key.Equals(Path.GetFileName(p), StringComparison.OrdinalIgnoreCase)))
                    files.Add(new KeyValuePair<string, string>(Path.GetFileName(p), p));
            return files;
        }

        // `text` with the user name `user` in paths (\Users\name, /Users/name, the profile folder wherever it is) as <user>.
        public static string Scrub(string text, string user, string profile)
        {
            foreach (Regex r in Patterns(user, profile)) text = r.Replace(text, "$1<user>");
            return text;
        }

        // The names Scrub takes out: the user name and the profile folder's own name, where the account was renamed and
        // the folder kept the old name (1.4 review).
        static List<string> Names(string user, string profile)
        {
            List<string> names = new List<string>();
            if (!string.IsNullOrEmpty(user)) names.Add(user);
            string folder = string.IsNullOrEmpty(profile) ? "" : Path.GetFileName(profile.TrimEnd('\\', '/'));
            if (folder.Length > 0 && !names.Exists(n => n.Equals(folder, StringComparison.OrdinalIgnoreCase))) names.Add(folder);
            return names;
        }

        // What Scrub takes out, made once for LineScrub: the profile folder's parent with each separator, then any
        // \Users\ or /Users/, each followed by a name of Names (as a whole name: not Bob in Bobby).
        static List<Regex> Patterns(string user, string profile)
        {
            List<Regex> patterns = new List<Regex>();
            if (string.IsNullOrEmpty(user)) return patterns;
            foreach (string name in Names(user, profile))
            {
                if (!string.IsNullOrEmpty(profile) && Path.GetFileName(profile.TrimEnd('\\', '/')).Equals(name, StringComparison.OrdinalIgnoreCase) && Path.GetDirectoryName(profile.TrimEnd('\\', '/')) != null)
                {
                    string parent = Path.GetDirectoryName(profile.TrimEnd('\\', '/'));
                    foreach (string sep in new string[] { "\\", "/", "\\\\" })
                        patterns.Add(new Regex("(" + Regex.Escape(parent.Replace("\\", sep).TrimEnd('\\', '/') + sep) + ")" + Regex.Escape(name) + @"(?![\w.-])", RegexOptions.IgnoreCase));
                }
                patterns.Add(new Regex(@"([\\/]Users[\\/]+)" + Regex.Escape(name) + @"(?![\w.-])", RegexOptions.IgnoreCase));
            }
            return patterns;
        }

        // launcher.ini without the Saves tab's notes (save_note.*: the player's own words, 1.4 review).
        public static string NoNotes(string ini)
        {
            StringBuilder b = new StringBuilder();
            foreach (string line in ini.Split('\n'))
                if (!line.TrimStart().StartsWith("save_note.", StringComparison.OrdinalIgnoreCase)) b.Append(line).Append('\n');
            return b.ToString().TrimEnd('\n') + (ini.EndsWith("\n") ? "\n" : "");
        }

        // Scrub for the logs the launcher writes line by line (precompile.log and the game's larp-*.log; issue #309: the
        // folders in them had the Windows user name), with its patterns made once: a line without the name is
        // given back as it is.
        public static Func<string, string> LineScrub(string user, string profile)
        {
            List<Regex> patterns = Patterns(user, profile);
            List<string> names = Names(user, profile);
            return delegate(string line)
            {
                if (line == null || patterns.Count == 0 || !names.Exists(n => line.IndexOf(n, StringComparison.OrdinalIgnoreCase) >= 0)) return line;
                foreach (Regex r in patterns) line = r.Replace(line, "$1<user>");
                return line;
            };
        }

        // LineScrub for this PC's user.
        public static Func<string, string> LineScrub()
        {
            return LineScrub(Environment.UserName, Environment.GetFolderPath(Environment.SpecialFolder.UserProfile));
        }

        // Writes `zip`: each file read shared (the game may still be writing its log) and scrubbed, one over `max`
        // bytes left out and said at the end of system.txt, which comes last. With a settings.ini, saves-tree.txt: the names
        // under the saves folder beside it (#350), names only.
        public static void Write(string zip, List<KeyValuePair<string, string>> files, string system, long max, string user, string profile)
        {
            StringBuilder skipped = new StringBuilder();
            using (FileStream fs = new FileStream(zip, FileMode.CreateNew))
            using (ZipArchive z = new ZipArchive(fs, ZipArchiveMode.Create))
            {
                foreach (KeyValuePair<string, string> f in files)
                {
                    long size = new FileInfo(f.Value).Length;
                    if (size > max) { skipped.AppendLine("Left out: " + f.Key + " (" + (size >> 20) + " MB, over " + (max >> 20) + " MB)"); continue; }
                    if (f.Key.EndsWith(".dmp", StringComparison.OrdinalIgnoreCase))
                    {
                        // A crash dump (binary): the user name in its paths overwritten in place, the same length.
                        byte[] bytes = File.ReadAllBytes(f.Value);
                        ScrubBytes(bytes, Names(user, profile));
                        using (Stream w = z.CreateEntry(f.Key).Open()) w.Write(bytes, 0, bytes.Length);
                        continue;
                    }
                    string text;
                    using (FileStream r = new FileStream(f.Value, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                    using (StreamReader sr = new StreamReader(r, Encoding.UTF8)) text = sr.ReadToEnd();
                    if (f.Key.Equals("launcher.ini", StringComparison.OrdinalIgnoreCase)) text = NoNotes(text);
                    Entry(z, f.Key, Scrub(text, user, profile));
                }
                KeyValuePair<string, string> ini = files.Find(f => f.Key.Equals("settings.ini", StringComparison.OrdinalIgnoreCase));
                if (ini.Value != null) Entry(z, "saves-tree.txt", Scrub(SavesGuard.Tree(Path.Combine(Path.GetDirectoryName(ini.Value), "saves"), user, SavesGuard.MostNames), user, profile));
                Entry(z, "system.txt", Scrub(system + skipped, user, profile));
            }
        }

        // The newest crash dump larp wrote into the logs folder (larp-crash-*.dmp, 1.5: the crash report names it),
        // when it was written in the 24 h before `now`; null otherwise.
        public static string NewestDump(string logDir, DateTime now)
        {
            if (!Directory.Exists(logDir)) return null;
            string newest = null;
            foreach (string d in Directory.GetFiles(logDir, "larp-crash-*.dmp"))
                if (newest == null || File.GetLastWriteTime(d) > File.GetLastWriteTime(newest)) newest = d;
            return newest != null && now - File.GetLastWriteTime(newest) <= TimeSpan.FromHours(24) ? newest : null;
        }

        // Overwrites every `names` in `bytes` (ASCII and UTF-16, any case, as a whole name in a path: after \ or /)
        // with x's of the same length, so a crash dump's module paths lose the user name and the dump stays whole.
        public static void ScrubBytes(byte[] bytes, List<string> names)
        {
            foreach (string name in names)
            {
                if (string.IsNullOrEmpty(name)) continue;
                for (int width = 1; width <= 2; width++)
                {
                    int n = name.Length * width;
                    for (int at = width; at + n <= bytes.Length; at++)
                    {
                        if (bytes[at - width] != '\\' && bytes[at - width] != '/') continue;
                        if (width == 2 && bytes[at - 1] != 0) continue;
                        bool same = true;
                        for (int i = 0; i < name.Length && same; i++)
                        {
                            byte b = bytes[at + i * width];
                            same = name[i] < 128 && char.ToLowerInvariant((char)b) == char.ToLowerInvariant(name[i]) && (width == 1 || bytes[at + i * 2 + 1] == 0);
                        }
                        int after = at + n;
                        bool whole = after >= bytes.Length || !(char.IsLetterOrDigit((char)bytes[after]) || bytes[after] == '.' || bytes[after] == '-' || bytes[after] == '_') || (width == 2 && after + 1 < bytes.Length && bytes[after + 1] != 0);
                        if (!same || !whole) continue;
                        for (int i = 0; i < name.Length; i++) bytes[at + i * width] = (byte)'x';
                    }
                }
            }
        }

        static void Entry(ZipArchive z, string name, string text)
        {
            using (StreamWriter w = new StreamWriter(z.CreateEntry(name).Open(), new UTF8Encoding(false))) w.Write(text);
        }

        // The PC and larp, one line each, for system.txt. `heap`: launcher.ini's shader heap state (MainForm.HeapKept).
        public static string System_(string larp, string buildTxt, bool dev, string heap = "")
        {
            StringBuilder s = new StringBuilder();
            s.AppendLine("Made: " + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss zzz"));
            s.AppendLine("Developer mode: " + (dev ? "ON (LARP_DEV=1: test switches known to break the game take effect)" : "off"));
            s.AppendLine("Launcher: " + Assembly.GetExecutingAssembly().GetName().Version.ToString(3));
            try { if (buildTxt != null && File.Exists(buildTxt)) s.AppendLine("Build: " + File.ReadAllLines(buildTxt)[0]); } catch (Exception) { }
            s.AppendLine("larp.exe: " + (larp ?? "not found"));
            // The program Play started this session (1.4: larp.exe or larp-avx2.exe, CpuLevel.cs).
            CpuLevel.Choice cpu = CpuLevel.Last;
            s.AppendLine("CPU build: " + (cpu != null ? cpu.Line : larp == null ? "no larp.exe" : "not chosen yet this session (" + (File.Exists(CpuLevel.AvxBeside(larp)) ? "" : "no ") + CpuLevel.AvxName + " beside larp.exe)"));
            s.AppendLine("Windows: " + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName") + " " + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "DisplayVersion")
                + " (build " + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuild") + "." + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "UBR") + ")");
            s.AppendLine("Processor: " + Reg(@"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").Trim() + ", " + Environment.ProcessorCount + " threads");
            s.AppendLine(string.Format("RAM: {0:0.0} GB", Machine.RamGB()));
            double vram;
            string card = Machine.Card(out vram);
            s.AppendLine(string.Format("Card larp picks: {0}, {1:0.0} GB", card ?? "none found", vram));
            s.AppendLine("NVIDIA shader heap: " + MainForm.HeapWord(heap, MainForm.HeapCheck(card)));
            s.AppendLine("Windows Developer Mode: " + WinDevMode.Word(WinDevMode.On()));
            try
            {
                using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT Name, DriverVersion, DriverDate, ConfigManagerErrorCode FROM Win32_VideoController"))
                    foreach (System.Management.ManagementBaseObject o in q.Get())
                        s.AppendLine("Card: " + o["Name"] + ", driver " + o["DriverVersion"] + " (" + o["DriverDate"] + "), error code " + o["ConfigManagerErrorCode"]);
            }
            catch (Exception e) { s.AppendLine("Cards: WMI failed: " + e.Message); }
            foreach (Screen sc in Screen.AllScreens)
                s.AppendLine("Display " + sc.DeviceName + (sc.Primary ? " (main)" : "") + ": " + sc.Bounds.Width + "x" + sc.Bounds.Height + " at " + Display.Hz(sc.DeviceName) + " Hz");
            return s.ToString();
        }

        static string Reg(string key, string value)
        {
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(key))
                    return k == null ? "?" : (k.GetValue(value) ?? "?").ToString();
            }
            catch (Exception) { return "?"; }
        }

        // The files of a bug report: the logs, precompile.log (1.4: the shader preparation's own log), the game's
        // settings.ini and crashes.log (larp's line per crash), the newest crash dump of the last 24 h (1.5), the
        // bindings.ini in use, launcher.ini and BUILD.txt.
        public static List<KeyValuePair<string, string>> Collect(Store store, string larp, string build)
        {
            string ini = larp == null ? null : Settings.IniFile(store, larp);
            return Files(Store.LogDir, DateTime.Now, Path.Combine(Store.LogDir, "precompile.log"), Path.Combine(Store.LogDir, "launcher.log"),
                ini, ini == null ? null : Path.Combine(Path.GetDirectoryName(ini), "crashes.log"), NewestDump(Store.LogDir, DateTime.Now),
                larp == null ? null : Settings.BindingsFile(store, Settings.Options(), larp), Path.Combine(Store.Dir, "launcher.ini"), build);
        }

        // The zip on the Desktop for this launcher's folders; its path.
        public static string Save(Store store, string larp)
        {
            string build = Settings.BuildTxt(larp);
            string ini = larp == null ? null : Settings.IniFile(store, larp);
            List<KeyValuePair<string, string>> files = Collect(store, larp, build);
            string zip = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "dilih-stable-bug-report-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".zip");
            Write(zip, files, System_(larp, build, Settings.Dev(store), store.Get("heap", "")), MaxBytes, Environment.UserName, Environment.GetFolderPath(Environment.SpecialFolder.UserProfile));
            return zip;
        }
    }
}
