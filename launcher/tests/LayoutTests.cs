// The install layout: the saves, settings.ini and cache in the install's data\ and cache\ again (owner 12-12), 1.4.0's
// in the user folder (DILIH_STABLE_HOME here, a temporary folder) used until the start's question moves them here or
// keeps them; a data folder chosen elsewhere made from the install where it lacks something, never overwritten; the old
// files of the layout before moved aside.
using System;
using System.Collections.Generic;
using System.IO;

namespace Larp
{
    static partial class LauncherTests
    {
        static void LayoutTests(Opt[] opts)
        {
            string user = Settings.UserDir();
            Same("layout: the user folder is the test's", user.Contains("larp-launcher-test-user-").ToString(), "True");
            string top = Temp("layout");
            try
            {
                // Defaults: data and cache in the install's own folder, as before 1.4.
                string install = Path.Combine(top, "dilih-stable"), larp = Path.Combine(install, @"bin\larp.exe");
                Touch(larp, "", 0);
                Touch(Path.Combine(install, @"data\7952987A\settings.ini"), "[picture]\n", 0);
                Dictionary<string, string> env = Settings.Environment_(new Store(), opts, larp);
                Same("layout: defaults", env["LARP_DATA_DIR"] + "|" + env["LARP_CACHE_DIR"] + "|" + Settings.IniFile(new Store(), larp),
                    Path.Combine(install, "data") + "|" + Path.Combine(install, "cache") + "|" + Path.Combine(install, @"data\7952987A\settings.ini"));
                // 1.4.0's in the user folder (saves, a cache) and none of the install's own (the package's settings.ini is
                // not its own): the user folder's, until moved or kept.
                Touch(Path.Combine(user, @"data\7952987A\saves\0009000000000001\slot"), "save", 0);
                Touch(Path.Combine(user, @"cache\shaders\a"), "x", 0);
                Directory.CreateDirectory(Path.Combine(install, "cache"));
                env = Settings.Environment_(new Store(), opts, larp);
                Same("layout: 1.4.0's user folder while the install has none", env["LARP_DATA_DIR"] + "|" + env["LARP_CACHE_DIR"], Path.Combine(user, "data") + "|" + Path.Combine(user, "cache"));
                Touch(Path.Combine(install, @"cache\shaders\a"), "x", 0);
                Touch(Path.Combine(install, @"data\7952987A\saves\0009000000000001\slot"), "save", 0);
                env = Settings.Environment_(new Store(), opts, larp);
                Same("layout: the install's once it has its own", env["LARP_DATA_DIR"] + "|" + env["LARP_CACHE_DIR"], Path.Combine(install, "data") + "|" + Path.Combine(install, "cache"));
                Directory.Delete(Path.Combine(user, "data"), true);
                Directory.Delete(Path.Combine(user, "cache"), true);
                string chosen = Path.Combine(top, "mine");
                Directory.CreateDirectory(chosen);
                Same("layout: a chosen folder wins", Settings.CacheDir(Stored("cache_dir", chosen), larp) + "|" + Settings.DataDir(Stored("data_dir", chosen)), chosen + "|" + chosen);
                Same("layout: BUILD.txt in bin\\ first", Settings.BuildTxt(larp) == Path.Combine(install, @"bin\BUILD.txt") ? "bin" : Settings.BuildTxt(larp), Path.Combine(Path.GetDirectoryName(System.Windows.Forms.Application.ExecutablePath), "BUILD.txt"));
                Touch(Path.Combine(install, @"bin\BUILD.txt"), "dilih-stable 1.4", 0);
                Same("layout: BUILD.txt in bin\\", Settings.BuildTxt(larp), Path.Combine(install, @"bin\BUILD.txt"));
                Directory.Delete(Path.Combine(install, "cache"), true);
                Directory.Delete(Path.Combine(install, "data"), true);

                SeedTests(top);
                RelocateTests(top);
                TidyTests(top);
            }
            finally
            {
                try { Directory.Delete(top, true); } catch (IOException) { }
                try { if (Directory.Exists(user)) Directory.Delete(user, true); } catch (IOException) { }
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }
            }
        }

        // The four cases (owner 12-11): saves copied into an empty user folder, the install untouched; the user's own
        // saves kept and nothing overwritten; a missing settings.ini from the install's; nothing anywhere: the built-in one.
        static void SeedTests(string top)
        {
            string install = Path.Combine(top, @"seed\install\data"), to = Path.Combine(top, @"seed\user\data");
            Touch(Path.Combine(install, @"7952987A\saves\0009000000000001\slot1"), "install save 1", 3);
            Touch(Path.Combine(install, @"7952987A\saves\0009000000000001\slot2"), "install save 2", 3);
            Touch(Path.Combine(install, @"7952987A\settings.ini"), "[picture]\nupscaler = fsr\n", 3);
            Touch(Path.Combine(install, @"7952987A\storage\state.bin"), "state", 3);
            Touch(Path.Combine(install, @"7952987A\temp\scratch"), "temp", 3);
            Touch(Path.Combine(install, @"7952987A\crashes.log"), "log", 3);
            Seed.Result r = Seed.Data(install, to, "[picture]\nbuilt in\n");
            Same("seed: saves copied into an empty user folder", r.Saves + " " + r.Files + " " + File.ReadAllText(Path.Combine(to, @"7952987A\saves\0009000000000001\slot2"))
                + " " + File.ReadAllText(Path.Combine(to, @"7952987A\settings.ini")).Contains("fsr") + " " + File.Exists(Path.Combine(to, @"7952987A\storage\state.bin"))
                + " " + Directory.Exists(Path.Combine(to, @"7952987A\temp")) + " " + File.Exists(Path.Combine(to, @"7952987A\crashes.log")) + " " + r.BuiltIn + " " + (r.Error ?? "ok"),
                "2 4 install save 2 True True False False False ok");
            Same("seed: said once, for the player", (r.Lines.Count > 0 && r.Lines[0].StartsWith("Your saves were copied to " + to)).ToString(), "True");
            Same("seed: the install untouched", File.ReadAllText(Path.Combine(install, @"7952987A\saves\0009000000000001\slot1")) + " " + File.Exists(Path.Combine(install, @"7952987A\temp\scratch"))
                + " " + Directory.GetFiles(install, "*", SearchOption.AllDirectories).Length, "install save 1 True 6");
            Same("seed: nothing again", Seed.Data(install, to, "[picture]\nbuilt in\n").Lines.Count.ToString(), "0");

            // The user's own saves and settings win: the install's other saves are not copied, a line says so.
            File.WriteAllText(Path.Combine(to, @"7952987A\saves\0009000000000001\slot1"), "my progress");
            File.WriteAllText(Path.Combine(to, @"7952987A\settings.ini"), "[picture]\nupscaler = dlss\n");
            File.Delete(Path.Combine(to, @"7952987A\saves\0009000000000001\slot2"));
            r = Seed.Data(install, to, "[picture]\nbuilt in\n");
            Same("seed: the user's saves kept, nothing overwritten", r.Saves + " " + r.Files + " " + r.OtherSaves + " " + File.ReadAllText(Path.Combine(to, @"7952987A\saves\0009000000000001\slot1"))
                + " " + File.Exists(Path.Combine(to, @"7952987A\saves\0009000000000001\slot2")) + " " + File.ReadAllText(Path.Combine(to, @"7952987A\settings.ini")).Contains("dlss"),
                "0 0 True my progress False True");
            Same("seed: a line notes the install's other saves", (r.Lines.Count == 1 && r.Lines[0].Contains("has other saves") && r.Lines[0].Contains("were kept")).ToString(), "True");

            // A missing settings.ini: from the install's default (the package's data\7952987A\settings.ini).
            File.Delete(Path.Combine(to, @"7952987A\settings.ini"));
            r = Seed.Data(install, to, "[picture]\nbuilt in\n");
            Same("seed: settings.ini from the install's", r.Settings + " " + r.BuiltIn + " " + File.ReadAllText(Path.Combine(to, @"7952987A\settings.ini")).Contains("fsr")
                + " " + File.ReadAllText(Path.Combine(to, @"7952987A\saves\0009000000000001\slot1")), "True False True my progress");

            // Nothing anywhere: the built-in defaults; an install without data\ is no install data.
            string empty = Path.Combine(top, @"seed\fresh\data");
            r = Seed.Data(Path.Combine(top, @"seed\none\data"), empty, "[picture]\nbuilt in\n");
            Same("seed: nothing anywhere, the built-in defaults", r.BuiltIn + " " + r.Saves + " " + File.ReadAllText(Path.Combine(empty, @"7952987A\settings.ini")).Trim(), "True 0 [picture]\nbuilt in");
            Same("seed: the install and the user folder the same", Seed.Data(empty, empty, null).Lines.Count.ToString(), "0");
            // The launcher has the package's default settings.ini built in.
            string builtIn = Seed.BuiltInIni();
            Same("seed: built-in settings.ini", (builtIn != null && builtIn.Contains("[picture]") && builtIn.Contains("frame_rate") && !builtIn.Contains("rt_clarity")).ToString(), "True");
        }

        // 1.4.0's data and cache in the user folder brought back into the install (owner 12-12): asked once, only when
        // the install has none of its own; Keep points the folders at the user folder; Move renames on the same drive or
        // copies, checks and deletes, with what the install had moved aside; no room: Keep only.
        static void RelocateTests(string top)
        {
            string user = Settings.UserDir(), install = Path.Combine(top, "back");
            Func<string, long> roomy = d => 500L << 30, tight = d => 20L << 30, full = d => 1L << 20;
            Same("back: nothing in the user folder, nothing to ask", Relocate.Back(new Store(), install, roomy).Count.ToString(), "0");
            Touch(Path.Combine(user, @"data\7952987A\saves\0009000000000001\slot"), "save", 0);
            Touch(Path.Combine(user, @"data\7952987A\settings.ini"), "[picture]\nmine\n", 0);
            Touch(Path.Combine(user, @"cache\shaders\0123456789abcdef\a"), "aaaa", 0);
            Touch(Path.Combine(install, @"data\7952987A\settings.ini"), "[picture]\npackage\n", 0);
            List<Relocate.Plan> l = Relocate.Back(new Store(), install, roomy);
            Same("back: data and cache to bring back", l.Count + " " + l[0].Name + "|" + l[0].Old + "|" + l[0].New + " " + l[1].Name + " " + l[0].SameDrive + " " + l[0].Fits + " " + l[0].Low,
                "2 data|" + Path.Combine(user, "data") + "|" + Path.Combine(install, "data") + " cache True True False");
            Same("back: asked once", Relocate.Back(Stored(Relocate.AskedKey, "kept"), install, roomy).Count + " " + Relocate.Back(Stored(Relocate.AskedKey, "moved"), install, roomy).Count, "0 0");
            Same("back: a folder set is left alone", Relocate.Back(Stored("data_dir", @"Z:\mine"), install, roomy).Count + " " + Relocate.Back(Stored("data_dir", @"Z:\mine", "cache_dir", @"Z:\c"), install, roomy).Count, "1 0");
            Touch(Path.Combine(install, @"cache\x"), "x", 0);
            Same("back: the install's own cache is kept, not asked", Relocate.Back(new Store(), install, roomy).Count.ToString(), "1");
            Directory.Delete(Path.Combine(install, "cache"), true);
            // The question: Move first when it fits; short of space Keep first; no room Keep only.
            string[] buttons;
            Relocate.Text(l, install, out buttons);
            Same("back: buttons", string.Join("/", buttons), "Move here/Keep using AppData/Not now");
            foreach (Relocate.Plan p in l) { p.SameDrive = false; }
            l = Relocate.Back(new Store(), install, tight);
            foreach (Relocate.Plan p in l) { p.SameDrive = false; p.Free = tight(null); p.Fits = p.Bytes + (2L << 30) < p.Free; p.Low = p.Free - p.Bytes < Relocate.LowBytes; }
            string said = Relocate.Text(l, install, out buttons);
            Same("back: short of space, Keep first", string.Join("/", buttons) + " " + said.Contains("under 25 GB left"), "Keep using AppData/Move here/Not now True");
            foreach (Relocate.Plan p in l) { p.Free = full(null); p.Fits = false; }
            said = Relocate.Text(l, install, out buttons);
            Same("back: no room, Keep only", string.Join("/", buttons) + " " + said.Contains("do not fit") + " " + said.Contains("Not now (or closing this window)"), "Keep using AppData/Not now True True");
            // Keep: the folders point at the user folder's, never asked again.
            Store kept = new Store();
            Relocate.Keep(kept, l);
            Same("back: kept", kept.Get("data_dir", "") + "|" + kept.Get("cache_dir", "") + " " + kept.Get(Relocate.AskedKey, "") + " " + Relocate.Back(kept, install, roomy).Count,
                Path.Combine(user, "data") + "|" + Path.Combine(user, "cache") + " kept 0");
            // Moved across drives: a copy cancelled leaves everything as it was.
            l = Relocate.Back(new Store(), install, roomy);
            foreach (Relocate.Plan p in l) p.SameDrive = false;
            DateTime now = new DateTime(2026, 12, 12, 10, 0, 0);
            string cancelled = "no";
            try { Relocate.Move(l[0], now, n => { }, () => true); }
            catch (OperationCanceledException) { cancelled = "yes"; }
            Same("back: copy cancelled", cancelled + " " + File.Exists(Path.Combine(user, @"data\7952987A\saves\0009000000000001\slot")) + " " + File.ReadAllText(Path.Combine(install, @"data\7952987A\settings.ini")).Trim()
                + " " + Directory.Exists(Path.Combine(install, "data.moving")), "yes True [picture]\npackage False");
            long moved = 0;
            Relocate.Move(l[0], now, n => moved += n, () => false);
            string aside = Path.Combine(install, @"update\data-before-move-20261212-100000");
            Same("back: data copied, checked, old deleted, the package's aside", File.ReadAllText(Path.Combine(install, @"data\7952987A\settings.ini")).Trim() + " " + File.Exists(Path.Combine(install, @"data\7952987A\saves\0009000000000001\slot"))
                + " " + Directory.Exists(Path.Combine(user, "data")) + " " + File.ReadAllText(Path.Combine(aside, @"7952987A\settings.ini")).Trim() + " " + (moved == l[0].Bytes),
                "[picture]\nmine True False [picture]\npackage True");
            // Same drive: renamed; an empty install cache is simply replaced.
            Directory.CreateDirectory(Path.Combine(install, "cache"));
            l[1].SameDrive = true;
            Relocate.Move(l[1], now, n => { }, () => false);
            Same("back: cache renamed", File.ReadAllText(Path.Combine(install, @"cache\shaders\0123456789abcdef\a")) + " " + Directory.Exists(Path.Combine(user, "cache")) + " " + Directory.Exists(Path.Combine(install, @"update\cache-before-move-20261212-100000")),
                "aaaa False False");
            Same("back: nothing left to ask", Relocate.Back(new Store(), install, roomy).Count.ToString(), "0");
            Same("back: folders compared", (Relocate.Differs(Path.Combine(install, "cache"), Path.Combine(install, "cache")) ?? "same") + " " + (Relocate.Differs(Path.Combine(install, "cache"), Path.Combine(install, "data")) != null), "same True");
            // By contents, not size (1.4 review): a file of the same size with other bytes differs.
            Touch(Path.Combine(install, @"cmp1\a\x"), "abcd", 0);
            Touch(Path.Combine(install, @"cmp2\a\x"), "abce", 0);
            Same("back: compared by contents", Relocate.Differs(Path.Combine(install, "cmp1"), Path.Combine(install, "cmp2")) ?? "same", @"a\x");
            // The package's settings.ini is not settings from before (a fresh install is still asked for the console's).
            string ini = Path.Combine(install, @"fresh\settings.ini");
            Touch(ini, Seed.BuiltInIni() ?? "", 0);
            bool package = Seed.FromBefore(ini);
            File.AppendAllText(ini, "\nupscaler = fsr\n");
            Same("back: the package's settings.ini is not from before", package + " " + Seed.FromBefore(ini) + " " + Seed.FromBefore(Path.Combine(install, @"none\settings.ini")), "False True False");
        }

        static void TidyTests(string top)
        {
            string install = Path.Combine(top, "tidy");
            foreach (string f in new string[] { "larp-launcher.exe", "configure.cmd", "series-x.cmd", "series-s.cmd", "options.ini", "controls.ini", "HOW-TO-PLAY.txt", @"bin\launch.ps1", @"bin\configure.ps1", "BUILD.txt", "SOURCE-OFFER.txt", @"licenses\dlss\LICENSE.txt", "README.txt", "dilih-stable.exe", "game-dir.txt" })
                Touch(Path.Combine(install, f), f, 0);
            DateTime now = new DateTime(2026, 12, 11, 12, 0, 0);
            Same("tidy: not a 1.4 install, nothing moved", Relocate.Tidy(install, Path.Combine(install, "dilih-stable.exe"), now).Count.ToString(), "0");
            Touch(Path.Combine(install, @"bin\BUILD.txt"), "dilih-stable 1.4", 0);
            Touch(Path.Combine(install, @"bin\licenses\dlss\LICENSE.txt"), "x", 0);
            Touch(Path.Combine(install, @"bin\SOURCE-OFFER.txt"), "x", 0);
            // 1.4.0 renamed: bin\larp-v3.exe goes once bin\larp-avx2.exe is there. 1.4.0's update\old-files-*: its program
            // files go, a folder with the player's options.ini stays with it, an empty one goes.
            Touch(Path.Combine(install, @"bin\larp-v3.exe"), "x", 0);
            Touch(Path.Combine(install, @"bin\larp-avx2.exe"), "x", 0);
            Touch(Path.Combine(install, @"update\old-files-20261210-0900\larp-launcher.exe"), "x", 0);
            Touch(Path.Combine(install, @"update\old-files-20261210-0900\options.ini"), "mine", 0);
            Touch(Path.Combine(install, @"update\old-files-20261210-0800\bin\launch.ps1"), "x", 0);
            Touch(Path.Combine(install, @"update\before-1.4.0\bin\larp.exe"), "x", 0);
            Touch(Path.Combine(install, @"update\before-1.4.0\dilih-stable.exe"), "x", 0);
            Touch(Path.Combine(install, @"update\before-1.4.0\" + Updates.Applied), "1.4.1", 0);
            // An update whose putting back failed has no marker: its folder, the only copy of some files, stays.
            Touch(Path.Combine(install, @"update\before-1.3.9\bin\larp.exe"), "x", 0);
            List<string> gone = Relocate.Tidy(install, Path.Combine(install, "dilih-stable.exe"), now);
            Same("tidy: the old program files deleted", string.Join(" ", gone.ToArray()), @"larp-launcher.exe configure.cmd series-x.cmd series-s.cmd HOW-TO-PLAY.txt bin\launch.ps1 bin\configure.ps1 BUILD.txt SOURCE-OFFER.txt licenses\ bin\larp-v3.exe update\old-files-20261210-0800\bin\launch.ps1 update\old-files-20261210-0900\larp-launcher.exe update\before-1.4.0\");
            Same("tidy: the rest kept", File.Exists(Path.Combine(install, "README.txt")) + " " + File.Exists(Path.Combine(install, "dilih-stable.exe")) + " " + File.Exists(Path.Combine(install, "game-dir.txt"))
                + " " + File.Exists(Path.Combine(install, @"bin\BUILD.txt")) + " " + File.ReadAllText(Path.Combine(install, "options.ini")) + " " + File.Exists(Path.Combine(install, "controls.ini"))
                + " " + File.Exists(Path.Combine(install, @"bin\larp-avx2.exe")) + " " + File.ReadAllText(Path.Combine(install, @"update\old-files-20261210-0900\options.ini"))
                + " " + Directory.Exists(Path.Combine(install, @"update\old-files-20261210-0800")) + " " + File.Exists(Path.Combine(install, @"update\before-1.3.9\bin\larp.exe")), "True True True True options.ini True True mine False True");
            // The launcher running is never moved (an old-named launcher started by hand).
            Touch(Path.Combine(install, "larp-launcher.exe"), "", 0);
            Same("tidy: the running launcher stays", Relocate.Tidy(install, Path.Combine(install, "larp-launcher.exe"), now.AddMinutes(1)).Count + " " + File.Exists(Path.Combine(install, "larp-launcher.exe")), "0 True");
        }
    }
}
