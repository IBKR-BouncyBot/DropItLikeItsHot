// What the launcher starts as administrator is checked first (1.4 security review): larp.exe or larp-avx2.exe (the
// NVIDIA shader heap, Windows Developer Mode) must have the SHA-256 the package built into this launcher
// (programs.sha256, scripts\package-testers.ps1), and the launcher itself (--fix) the SHA-256 its own file had when it
// started. The file stays open, shared for reading only, until Windows has started it, so it cannot be swapped between
// the check and the start. A mismatch refuses with a clear message and a WARN line. A launcher built without the list
// (a development build) checks larp's programs against nothing and says so in launcher.log.
// The other larp programs the launcher starts (cpu-level, pads, clean-cache, nvprofile without rights) get
// VISE_DISABLE_BOOTSTRAP=1: VISE never starts in them (Windows does not pass variables to an administrator start).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows.Forms;

namespace Larp
{
    static class AdminRun
    {
        public const string Resource = "programs.sha256";

        // VISE's own switch: its DLL does not start itself in the program.
        public static void NoVise(ProcessStartInfo i)
        {
            if (!i.UseShellExecute) i.EnvironmentVariables["VISE_DISABLE_BOOTSTRAP"] = "1";
        }

        // The list (file name, lower case -> SHA-256, upper case) from sha256sum's format; empty for none.
        public static Dictionary<string, string> Parse(string text)
        {
            Dictionary<string, string> l = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (string raw in (text ?? "").Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length < 66 || !MfgUnlocker.Hex(line.Substring(0, 64)) || line[64] != ' ') continue;
                l[line.Substring(65).TrimStart(' ', '*').Trim()] = line.Substring(0, 64).ToUpperInvariant();
            }
            return l;
        }

        // This launcher's list (null: built without one).
        static Dictionary<string, string> Built()
        {
            using (Stream s = Assembly.GetExecutingAssembly().GetManifestResourceStream(Resource))
            {
                if (s == null) return null;
                using (StreamReader r = new StreamReader(s)) return Parse(r.ReadToEnd());
            }
        }

        static string self;   // the launcher's own SHA-256 at its start

        // Called at the start (Program.Main): the launcher's file as it started.
        public static void Remember()
        {
            try { using (FileStream f = new FileStream(Application.ExecutablePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete)) self = Sha(f); }
            catch (Exception ex) { Store.Warn("the launcher's own SHA-256 could not be read", ex); }
        }

        static string Sha(Stream f)
        {
            using (SHA256 h = SHA256.Create()) return BitConverter.ToString(h.ComputeHash(f)).Replace("-", "");
        }

        // `exe` opened (others may only read it) and checked against `want` (its SHA-256; null: nothing to check
        // against). The open file, kept until the start; null with `refused` set on a mismatch or a file not readable.
        public static FileStream Hold(string exe, string want, out string refused)
        {
            refused = null;
            FileStream f;
            try { f = new FileStream(exe, FileMode.Open, FileAccess.Read, FileShare.Read); }
            catch (Exception ex) { refused = Path.GetFileName(exe) + " could not be opened to check it (" + ex.Message + ")."; return null; }
            if (want == null) return f;
            string got = Sha(f);
            if (got == want) return f;
            f.Dispose();
            refused = Path.GetFileName(exe) + " is not the file this version of dilih-stable came with (its SHA-256 differs), so it is not started with administrator rights.";
            return null;
        }

        // What `exe` (larp.exe or larp-avx2.exe in bin\, or this launcher) must hash to: the list's, the launcher's at
        // its start; null with `none` when there is nothing to check against.
        public static string Want(string exe, out string none)
        {
            none = null;
            if (string.Equals(Path.GetFullPath(exe), Path.GetFullPath(Application.ExecutablePath), StringComparison.OrdinalIgnoreCase))
            {
                if (self == null) none = "the launcher's own SHA-256 was not read at its start";
                return self;
            }
            Dictionary<string, string> l = Built();
            string want;
            if (l == null) { none = "this launcher was built without the programs' SHA-256 (a development build)"; return null; }
            if (!l.TryGetValue(Path.GetFileName(exe), out want)) return "-";   // not in the list: never matches
            return want;
        }

        // `i` started as administrator after the check, `wait` ms waited for its end; its exit code (-1: not started, -2:
        // no end in time). `refused`: why it was not started after the check (shown by the caller); also a WARN.
        public static int Start(ProcessStartInfo i, int wait, out string refused)
        {
            string none;
            string want = Want(i.FileName, out none);
            if (none != null) Store.Note("administrator start of " + Path.GetFileName(i.FileName) + ": not checked (" + none + ")");
            using (FileStream held = Hold(i.FileName, want, out refused))
            {
                if (held == null)
                {
                    Store.Warn("administrator start refused: " + refused);
                    return -1;
                }
                i.UseShellExecute = true; i.Verb = "runas";
                using (Process p = Process.Start(i))
                {
                    if (p == null) return -1;
                    return p.WaitForExit(wait) ? p.ExitCode : -2;
                }
            }
        }
    }
}
