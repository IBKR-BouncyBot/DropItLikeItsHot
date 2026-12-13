// The CPU build (1.4, launcher\CpuLevel.cs): larp-avx2.exe for Play and Prepare shaders where `larp cpu-level` says v3,
// the file is there, it is not left from another version and CPU build is Auto; larp.exe otherwise.
using System;
using System.IO;

namespace Larp
{
    static partial class LauncherTests
    {
        static void CpuLevelTests(Opt[] opts)
        {
            string larp = @"C:\x\bin\larp.exe", v3 = @"C:\x\bin\larp-avx2.exe";
            Func<CpuLevel.Choice, string> exe = c => (c.V3 ? "v3:" : "std:") + c.Exe;
            // cpu-level's answer: its last line, v3 or base; anything else none.
            Same("cpu: parse", string.Join(" ", new string[] { CpuLevel.Parse("v3\r\n"), CpuLevel.Parse("D3D12 runtime: asking\nbase\n"), CpuLevel.Parse("") ?? "null",
                CpuLevel.Parse(null) ?? "null", CpuLevel.Parse("V3") ?? "null", CpuLevel.Parse("v3 base") ?? "null", CpuLevel.Parse("error: x\n") ?? "null" }),
                "v3 base null null null null null");
            Same("cpu: v3, there, Auto -> larp-avx2.exe", exe(CpuLevel.Pick(larp, "v3", null, null, true, false)), "v3:" + v3);
            Same("cpu: base -> larp.exe", exe(CpuLevel.Pick(larp, "base", null, null, true, false)), "std:" + larp);
            Same("cpu: Standard -> larp.exe", exe(CpuLevel.Pick(larp, "v3", "standard", null, true, false)), "std:" + larp);
            Same("cpu: no larp-avx2.exe -> larp.exe", exe(CpuLevel.Pick(larp, "v3", null, null, false, false)), "std:" + larp);
            Same("cpu: no answer (error, timeout) -> larp.exe", exe(CpuLevel.Pick(larp, null, null, null, true, false)), "std:" + larp);
            Same("cpu: LARP_CPU_BUILD=standard in the launcher's environment -> larp.exe", exe(CpuLevel.Pick(larp, "v3", null, "standard", true, false)), "std:" + larp);
            Same("cpu: an older larp-avx2.exe -> larp.exe", exe(CpuLevel.Pick(larp, "v3", null, null, true, true)), "std:" + larp);
            Same("cpu: auto or another word is Auto", exe(CpuLevel.Pick(larp, "v3", "auto", "", true, false)) + " " + exe(CpuLevel.Pick(larp, "v3", "v3", null, true, false)), "v3:" + v3 + " v3:" + v3);
            Same("cpu: words for standard", "" + CpuLevel.Standard("standard") + CpuLevel.Standard(" Standard ") + CpuLevel.Standard("base") + CpuLevel.Standard("0")
                + CpuLevel.Standard(null) + CpuLevel.Standard("auto") + CpuLevel.Standard(""), "TrueTrueTrueTrueFalseFalseFalse");
            Same("cpu: the line names the program and why", CpuLevel.Pick(larp, "base", null, null, true, false).Line,
                "larp.exe: this processor lacks AVX2 or another x86-64-v3 feature");

            // The row: Auto by default and gives the run nothing; Standard gives LARP_CPU_BUILD=standard; Further switches too.
            Opt row = Array.Find(opts, o => o.Key == CpuLevel.Key);
            Same("cpu: the row", row == null ? "none" : row.Group + " " + row.Label + " " + row.Otherwise + " " + string.Join("/", row.Names), "Advanced CPU build auto Auto/Standard");
            Store s = new Store();
            Same("cpu: Auto writes no switch", (CpuLevel.RunSwitch(s) ?? "null") + " " + Settings.Environment_(s, opts, larp).ContainsKey(CpuLevel.Switch), "null False");
            s.Set(CpuLevel.Key, "standard");
            string had;
            Settings.Environment_(s, opts, larp).TryGetValue(CpuLevel.Switch, out had);
            Same("cpu: Standard", CpuLevel.RunSwitch(s) + " " + had, "standard standard");
            s.Set(CpuLevel.Key, "auto");
            s.Set("extra", "CPU_BUILD=standard");
            Same("cpu: Further switches", CpuLevel.RunSwitch(s) ?? "null", "standard");
            s.Set("extra", "LARP_CPU_BUILD=standard\nCPU_BUILD=auto");
            Same("cpu: Further switches, the last wins", CpuLevel.RunSwitch(s) ?? "null", "auto");

            // A folder without larp-avx2.exe: larp.exe, without asking larp (none is there to ask).
            string dir = Temp("cpu");
            try
            {
                string fake = Path.Combine(dir, "larp.exe");
                File.WriteAllText(fake, "");
                Same("cpu: chosen without larp-avx2.exe", exe(CpuLevel.Choose(new Store(), fake)), "std:" + fake);
                Same("cpu: programs", CpuLevel.Programs(fake).Count.ToString(), "1");
                File.WriteAllText(Path.Combine(dir, CpuLevel.AvxName), "");
                Same("cpu: programs with larp-avx2.exe", CpuLevel.Programs(fake).Count.ToString(), "2");
                // An empty larp.exe gives no answer: larp.exe.
                Same("cpu: chosen when larp gives no answer", exe(CpuLevel.Choose(new Store(), fake)), "std:" + fake);
            }
            finally { try { Directory.Delete(dir, true); } catch (Exception) { } }
            Same("cpu: help text", CpuLevel.Help, "Auto uses a build for CPUs with AVX2 (about 2013 on) when yours supports it; Standard always uses the build for every CPU.");
        }
    }
}
