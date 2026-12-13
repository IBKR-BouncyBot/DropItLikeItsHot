// Which program Play and Prepare shaders start (1.4): bin\larp-avx2.exe (larp-v3.exe in 1.4.0; renamed, "v3" read as
// an old program), the same larp built for processors with AVX2
// (x86-64-v3: most PCs from 2013 on), where this processor has it, the file is there and Settings > Advanced > CPU build
// is Auto; else bin\larp.exe, the build for every x86-64 processor. The standard larp.exe is asked once a session
// (`larp cpu-level`, apps\larp\src\cpu_level.rs: `v3` or `base`), hidden, at most 2 s; no answer, an error or a
// timeout keeps larp.exe. LARP_CPU_BUILD=standard (the row's Standard, Further switches' CPU_BUILD=standard, or the
// launcher's own environment) keeps larp.exe too. The choice is one line in launcher.log, each time it changes.
//
// The other larp commands (pads, clean-cache, zip-logs, windows-dev-mode) keep the standard larp.exe: they are the
// same in both. `larp nvprofile` runs with the chosen program, since NVIDIA's driver profile names the program.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading.Tasks;

namespace Larp
{
    static class CpuLevel
    {
        public const string Switch = "LARP_CPU_BUILD";
        public const string AvxName = "larp-avx2.exe";
        // 1.4.0's name for it: never started; deleted from bin\ by Relocate.Tidy where larp-avx2.exe is there.
        public const string OldAvxName = "larp-v3.exe";
        public const string Key = "cpu_build";
        public const string Help = "Auto uses a build for CPUs with AVX2 (about 2013 on) when yours supports it; Standard always uses the build for every CPU.";

        // A larp-avx2.exe this much older than larp.exe beside it is left from another version (a new larp.exe copied over
        // an install, a package without it unpacked over one): larp.exe runs. A package builds larp.exe first.
        public static readonly TimeSpan StaleAfter = TimeSpan.FromHours(1);

        // The program a run starts, whether it is larp-avx2.exe, and why.
        public class Choice
        {
            public string Exe, Why;
            public bool V3;
            public string Name { get { return Path.GetFileName(Exe ?? "larp.exe"); } }
            public string Line { get { return Name + ": " + Why; } }
        }

        // Settings > Advanced's row. Auto (the default) writes nothing; Standard gives the run LARP_CPU_BUILD=standard,
        // which its log names.
        public static Opt Row()
        {
            return new Opt(Group.Advanced, Key, "CPU build", "auto",
                new string[] { "auto", "standard" },
                new string[] { "Auto", "Standard" },
                Help + " Both are the same larp, built for different processors. The launcher's log (launcher.log) names the one each Play used.")
                { Env = Switch, Sets = new string[] { null, "standard" },
                  Notes = new string[] { "larp-avx2.exe where this processor has AVX2, else larp.exe.", "larp.exe, built for every x86-64 processor." } };
        }

        // Whether a value of LARP_CPU_BUILD asks for the standard build (null, "auto" or anything else: no).
        public static bool Standard(string value)
        {
            if (value == null) return false;
            switch (value.Trim().ToLowerInvariant())
            {
                case "standard": case "base": case "off": case "0": return true;
                default: return false;
            }
        }

        // `larp cpu-level`'s answer: "v3" or "base" from its last line, null for anything else.
        public static string Parse(string said)
        {
            if (said == null) return null;
            string last = null;
            foreach (string line in said.Split('\n')) if (line.Trim().Length > 0) last = line.Trim();
            return last == "v3" || last == "base" ? last : null;
        }

        // larp-avx2.exe beside `larp` (larp.exe).
        public static string AvxBeside(string larp) { return Path.Combine(Path.GetDirectoryName(larp), AvxName); }

        // The choice from what is known: `larp` (the standard larp.exe), `level` (cpu-level's answer; null: none),
        // `runSwitch` (LARP_CPU_BUILD from the row or Further switches), `launcherSwitch` (from the launcher's own
        // environment), whether larp-avx2.exe is there and whether it is older than larp.exe (StaleAfter).
        public static Choice Pick(string larp, string level, string runSwitch, string launcherSwitch, bool v3There, bool v3Stale)
        {
            Func<string, Choice> standard = why => new Choice { Exe = larp, Why = why };
            if (Standard(runSwitch)) return standard("CPU build is Standard");
            if (Standard(launcherSwitch)) return standard(Switch + "=" + launcherSwitch.Trim() + " in the launcher's environment");
            if (!v3There) return standard("no " + AvxName + " beside it");
            if (level == NotYet) return standard("the processor check (larp cpu-level) was not done yet");
            if (level == null) return standard("the processor check (larp cpu-level) gave no answer");
            if (level != "v3") return standard("this processor lacks AVX2 or another x86-64-v3 feature");
            if (v3Stale) return standard(AvxName + " is older than larp.exe, left from another version");
            return new Choice { Exe = AvxBeside(larp), V3 = true, Why = "this processor has AVX2 and CPU build is Auto" };
        }

        // LARP_CPU_BUILD as a run gets it from the launcher's settings: the row's (Standard: "standard"), then Further
        // switches' (CPU_BUILD= or LARP_CPU_BUILD=, the last wins), as Settings.Environment_ puts them in.
        public static string RunSwitch(Store s)
        {
            string v = s.Get(Key, "auto") == "standard" ? "standard" : null;
            foreach (string item in Settings.ExtraItems(s.Get("extra", "")))
            {
                int eq = item.IndexOf('=');
                if (eq > 0 && Switches.Full(item.Substring(0, eq)) == Switch) v = item.Substring(eq + 1).Trim();
            }
            return v;
        }

        static readonly object gate = new object();
        static Task<string> probe;
        static string probeFor, noted;
        static Choice last;

        // Starts the check of `larp` (the standard larp.exe) off this thread, once a session: at the launcher's start, so
        // Play finds it done.
        public static void Warm(string larp)
        {
            if (larp == null) return;
            lock (gate)
            {
                if (probe != null && probeFor == larp) return;
                probeFor = larp;
                probe = Task.Run(() => Ask(larp));
            }
        }

        // Level's answer while the check still runs and is not waited for.
        public const string NotYet = "not yet";

        // cpu-level's answer for `larp` ("v3", "base"; null: none; NotYet: not back within `ms`), asked once a session.
        public static string Level(string larp, int ms)
        {
            Warm(larp);
            Task<string> t;
            lock (gate) t = probe;
            try { return t.Wait(ms) ? t.Result : NotYet; }
            catch (Exception) { return null; }
        }

        // `larp cpu-level`, hidden: its answer, or null (not there, an error, no answer within 2 s).
        static string Ask(string larp)
        {
            try
            {
                if (!File.Exists(larp)) return null;
                ProcessStartInfo i = new ProcessStartInfo(larp, "cpu-level");
                i.WorkingDirectory = Path.GetDirectoryName(larp);
                i.UseShellExecute = false; i.CreateNoWindow = true; i.WindowStyle = ProcessWindowStyle.Hidden;
                i.RedirectStandardOutput = true; i.RedirectStandardError = true;   // (its stderr lines are not shown anywhere)
                AdminRun.NoVise(i);
                using (Process p = Process.Start(i))
                {
                    Task<string> said = p.StandardOutput.ReadToEndAsync();
                    p.StandardError.ReadToEndAsync();
                    if (!p.WaitForExit(2000)) { try { p.Kill(); } catch (Exception) { } return null; }
                    if (p.ExitCode != 0) return null;
                    return said.Wait(1000) ? Parse(said.Result) : null;
                }
            }
            catch (Exception) { return null; }
        }

        // The program a run of `larp` (the standard larp.exe; null: none) starts with the settings in `s`, noted in
        // launcher.log when it is not the one noted before. Off the window's thread: the check is waited for (3 s at most).
        public static Choice Choose(Store s, string larp) { return Choose(s, larp, 3000); }

        // On the window's thread (Play, the heap): never waited for (1.4 review), the standard larp.exe until it is back
        // (it starts with the launcher and takes well under a second).
        public static Choice ChooseNow(Store s, string larp) { return Choose(s, larp, 0); }

        static Choice Choose(Store s, string larp, int ms)
        {
            if (larp == null) return new Choice { Exe = null, Why = "no larp.exe" };
            string v3 = AvxBeside(larp);
            bool there = File.Exists(v3), stale = false;
            if (there)
            {
                try { stale = File.GetLastWriteTimeUtc(v3) < File.GetLastWriteTimeUtc(larp) - StaleAfter; }
                catch (Exception) { }
            }
            string level = there ? Level(larp, ms) : null;
            Choice c = Pick(larp, level, RunSwitch(s), Environment.GetEnvironmentVariable(Switch), there, stale);
            lock (gate)
            {
                last = c;
                if (c.Line != noted) { noted = c.Line; Store.Note("CPU build: " + c.Line); }
            }
            return c;
        }

        // The last choice this session (null: none yet), for the bug report.
        public static Choice Last { get { lock (gate) return last; } }

        // Whether larp runs: either program.
        public static bool Running()
        {
            foreach (string name in new string[] { "larp", "larp-avx2", "larp-v3" })
            {
                Process[] found = Process.GetProcessesByName(name);
                bool any = found.Length > 0;
                foreach (Process p in found) p.Dispose();
                if (any) return true;
            }
            return false;
        }

        // larp's programs in `bin` that are there: larp.exe, larp-avx2.exe (Windows' per-program graphics setting is set
        // for both).
        public static List<string> Programs(string larp)
        {
            List<string> all = new List<string>();
            if (larp == null) return all;
            all.Add(larp);
            if (File.Exists(AvxBeside(larp))) all.Add(AvxBeside(larp));
            return all;
        }
    }
}
