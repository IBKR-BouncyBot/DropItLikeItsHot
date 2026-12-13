// The 1.4 install layout: the saves, settings.ini and cache in the user folder (DILIH_STABLE_HOME here, a temporary
// folder), made from the install where they are missing and never overwritten; the cache moved out of an install that
// has one, kept there on request or when the user folder's drive is short of space; the old files of the layout before
// moved aside.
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
                // Defaults: data and cache in the user folder; the install's own cache\ while it still has files.
                string install = Path.Combine(top, "dilih-stable"), larp = Path.Combine(install, @"bin\larp.exe");
                Touch(larp, "", 0);
                Dictionary<string, string> env = Settings.Environment_(new Store(), opts, larp);
                Same("layout: defaults", env["LARP_DATA_DIR"] + "|" + env["LARP_CACHE_DIR"] + "|" + Settings.IniFile(new Store(), larp),
                    Path.Combine(user, "data") + "|" + Path.Combine(user, "cache") + "|" + Path.Combine(user, @"data\7952987A\settings.ini"));
                Directory.CreateDirectory(Path.Combine(install, "cache"));
                Same("layout: an empty install cache is not used", Settings.CacheDir(new Store(), larp), Path.Combine(user, "cache"));
                Touch(Path.Combine(install, @"cache\shaders\a"), "x", 0);
                Same("layout: the install's cache until it is moved", Settings.CacheDir(new Store(), larp), Path.Combine(install, "cache"));
                string chosen = Path.Combine(top, "mine");
                Directory.CreateDirectory(chosen);
                Same("layout: a chosen folder wins", Settings.CacheDir(Stored("cache_dir", chosen), larp) + "|" + Settings.DataDir(Stored("data_dir", chosen)), chosen + "|" + chosen);
                Same("layout: BUILD.txt in bin\\ first", Settings.BuildTxt(larp) == Path.Combine(install, @"bin\BUILD.txt") ? "bin" : Settings.BuildTxt(larp), Path.Combine(Path.GetDirectoryName(System.Windows.Forms.Application.ExecutablePath), "BUILD.txt"));
                Touch(Path.Combine(install, @"bin\BUILD.txt"), "dilih-stable 1.4", 0);
                Same("layout: BUILD.txt in bin\\", Settings.BuildTxt(larp), Path.Combine(install, @"bin\BUILD.txt"));
                Directory.Delete(Path.Combine(install, "cache"), true);

                SeedTests(top);
                CacheTests(top);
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
            Same("seed: built-in settings.ini", (builtIn != null && builtIn.Contains("[picture]") && builtIn.Contains("rt_clarity")).ToString(), "True");
        }

        static void CacheTests(string top)
        {
            string user = Settings.UserDir(), userCache = Path.Combine(user, "cache");
            string install = Path.Combine(top, "cacheinstall");
            Func<string, long> roomy = d => 500L << 30, tight = d => 10L << 30, full = d => 1L << 20;
            Same("cache: none to move", (Relocate.Find(new Store(), install, roomy) == null).ToString(), "True");
            Touch(Path.Combine(install, @"cache\shaders\0123456789abcdef\a"), "aaaa", 0);
            Touch(Path.Combine(install, @"cache\pipelines\blobs-10de\b"), "bb", 0);
            Same("cache: a Cache folder set is left alone", (Relocate.Find(Stored("cache_dir", @"Z:\x"), install, roomy) == null).ToString(), "True");
            Relocate.Plan p = Relocate.Find(new Store(), install, roomy);
            Same("cache: plan", p.Old + "|" + p.New + "|" + p.Bytes + " " + p.SameDrive + " " + p.Low + " " + p.Fits, Path.Combine(install, "cache") + "|" + userCache + "|6 True False True");
            // Short of space on another drive: offered to keep; it does not fit: keep only.
            p.SameDrive = false; p.Free = tight(null); p.Low = p.Free < Relocate.LowBytes; p.Fits = p.Bytes + (2L << 30) < p.Free;
            Same("cache: low space offers to keep it", p.Low + " " + p.Fits, "True True");
            Relocate.Plan far = Relocate.Find(new Store(), install, full);
            Same("cache: same drive always fits", far.Fits.ToString(), "True");
            Store kept = new Store();
            Relocate.Keep(kept, p);
            Same("cache: kept here sets the Cache folder", kept.Get("cache_dir", "") + " " + (Relocate.Find(kept, install, roomy) == null), Path.Combine(install, "cache") + " True");
            // Moved across drives (copied, checked, then the old one deleted); a copy cancelled leaves the old one whole.
            p.SameDrive = false;
            string cancelled = "no";
            try { Relocate.Move(p, n => { }, () => true); }
            catch (OperationCanceledException) { cancelled = "yes"; }
            Same("cache: copy cancelled", cancelled + " " + File.Exists(Path.Combine(install, @"cache\shaders\0123456789abcdef\a")) + " " + Directory.Exists(userCache) + " " + Directory.Exists(userCache + ".moving"), "yes True False False");
            long moved = 0;
            Relocate.Move(p, n => moved += n, () => false);
            Same("cache: copied to the user folder, old deleted", File.ReadAllText(Path.Combine(userCache, @"shaders\0123456789abcdef\a")) + " " + Directory.Exists(Path.Combine(install, "cache")) + " " + moved, "aaaa False 6");
            // Into a user cache with files: only what it lacks; same drive: moved.
            Touch(Path.Combine(install, @"cache\pipelines\blobs-10de\b"), "old b", 0);
            Touch(Path.Combine(install, @"cache\pipelines\blobs-1002\c"), "c", 0);
            p = Relocate.Find(new Store(), install, roomy);
            Relocate.Move(p, n => { }, () => false);
            Same("cache: merged, nothing overwritten", File.ReadAllText(Path.Combine(userCache, @"pipelines\blobs-10de\b")) + " " + File.ReadAllText(Path.Combine(userCache, @"pipelines\blobs-1002\c")) + " " + Directory.Exists(Path.Combine(install, "cache")), "bb c False");
            Same("cache: folders compared", (Relocate.Differs(userCache, userCache) ?? "same") + " " + (Relocate.Differs(userCache, install) != null), "same True");
            // A new install on a drive short of space... only when the user folder's drive is not its own and has no cache.
            Directory.Delete(userCache, true);
            string other = @"Q:\Games\dilih-stable";
            Same("cache: a new install's offer", (Relocate.Offer(new Store(), other, tight) ?? "none") + " | " + (Relocate.Offer(new Store(), other, roomy) ?? "none") + " | " + (Relocate.Offer(new Store(), install, tight) ?? "none")
                + " | " + (Relocate.Offer(Stored(Relocate.AskedKey, "1"), other, tight) ?? "none"), @"Q:\Games\dilih-stable\cache | none | none | none");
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
            List<string> moved = Relocate.Tidy(install, Path.Combine(install, "dilih-stable.exe"), now);
            string old = Path.Combine(install, @"update\old-files-20261211-1200");
            Same("tidy: the old layout's files moved aside", string.Join(" ", moved.ToArray()), @"larp-launcher.exe configure.cmd series-x.cmd series-s.cmd options.ini controls.ini HOW-TO-PLAY.txt bin\launch.ps1 bin\configure.ps1 BUILD.txt SOURCE-OFFER.txt licenses\");
            Same("tidy: kept, nothing deleted", File.Exists(Path.Combine(install, "README.txt")) + " " + File.Exists(Path.Combine(install, "dilih-stable.exe")) + " " + File.Exists(Path.Combine(install, "game-dir.txt"))
                + " " + File.Exists(Path.Combine(install, @"bin\BUILD.txt")) + " " + File.ReadAllText(Path.Combine(old, "options.ini")) + " " + File.Exists(Path.Combine(old, @"licenses\dlss\LICENSE.txt")), "True True True True options.ini True");
            // The launcher running is never moved (an old-named launcher started by hand).
            Touch(Path.Combine(install, "larp-launcher.exe"), "", 0);
            Same("tidy: the running launcher stays", Relocate.Tidy(install, Path.Combine(install, "larp-launcher.exe"), now.AddMinutes(1)).Count + " " + File.Exists(Path.Combine(install, "larp-launcher.exe")), "0 True");
        }
    }
}
