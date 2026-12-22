// VISE bundled (1.4): which of the release bundle's files go into bin\vise\ (the package script takes the same), the
// updater keeping the player's VISE files, and bringing a player's own scripts, mods and plugins over from an older folder.
using System;
using System.Collections.Generic;
using System.IO;

namespace Larp
{
    static partial class LauncherTests
    {
        static void ViseTests()
        {
            // The 0.4.0 bundle's entries: VISE's own files in, never its xinput1_4.dll, installer, tools or SDK;
            // vise-bundle.json (the bundle notes) in too: mod installers read VISE's version there (#435).
            string top = "VISE-Runner-Bundle-0.4.0-windows-x64";
            Func<string, string> target = e => { bool keep; string t = Vise.Target(top + "/" + e, top, out keep); return t == null ? "-" : t + (keep ? "(keep)" : ""); };
            Same("vise: bundle files taken", string.Join(" ", new string[] {
                    target("vise_core.dll"), target("vise.ini"), target("profiles/1.0.2.1.json"), target("plugins/vise-luau.asi"), target("plugins/.disabled/hello.asi"),
                    target("licenses/VISE.txt"), target("scripts/examples/freecam.luau"), target("mods/README.txt"), target("xinput1_4.dll"), target("Install-VISE.cmd"),
                    target("tools/vise-manage.py"), target("sdk/luau/vise.d.luau"), target("vise-bundle.json"), target("README.md"), target("scripts/lib/ui_kit_atlas.png") }),
                @"vise_core.dll vise.ini(keep) profiles\1.0.2.1.json plugins\vise-luau.asi - licenses\VISE.txt scripts\examples\freecam.luau(keep) mods\README.txt(keep) - - - - vise-bundle.json - -");
            Same("vise: the bundle's version", Vise.Version("VISE-Runner-Bundle-0.4.0-windows-x64.zip"), "0.4.0");

            // An update of dilih-stable: VISE's program files are replaced, the player's vise.ini, mods and scripts kept.
            string root = Temp("viseupd");
            try
            {
                Func<string, string> kept = rel => (Updates.Keep(rel, File.Exists(Path.Combine(root, rel))) || Updates.PlayersVise(rel, root)) ? "keep" : "put";
                Same("vise: a new install takes everything", kept(@"bin\vise\vise.ini") + " " + kept(@"bin\vise\scripts\autosave.luau") + " " + kept(@"bin\vise\vise_core.dll"), "put put put");
                Touch(Path.Combine(root, @"bin\vise\vise.ini"), "[vise]\ntick_hz = 60\nlog_level = debug\n", 0);
                Touch(Path.Combine(root, @"bin\vise\vise_core.dll"), "old", 0);
                Touch(Path.Combine(root, @"bin\vise\scripts\mine.luau"), "-- mine", 0);
                Touch(Path.Combine(root, @"bin\vise\mods\stream\x.ytd"), "mod", 0);
                // autosave.luau deleted by the player (to turn autosave off): not put back.
                Same("vise: an update keeps the player's", kept(@"bin\vise\vise.ini") + " " + kept(@"bin\vise\scripts\autosave.luau") + " " + kept(@"bin\vise\mods\stream\x.ytd")
                    + " " + kept(@"bin\vise\vise_core.dll") + " " + kept(@"bin\vise\plugins\vise-luau.asi") + " " + kept(@"bin\vise\VISE-version.txt") + " " + kept(@"bin\vise\profiles\1.0.2.1.json"),
                    "keep keep keep put put put put");
            }
            finally { Directory.Delete(root, true); }

            // Bringing over from an older folder where VISE was installed by hand: the player's own files only, nothing over
            // what is here but a vise.ini that differs.
            string dir = Temp("visecarry"), old = Path.Combine(dir, @"old\bin\vise"), here = Path.Combine(dir, @"new\bin\vise");
            try
            {
                foreach (string f in new string[] { "vise_core.dll", @"plugins\vise-luau.asi", @"plugins\vise-mnk.asi", @"profiles\1.0.2.1.json", "vise.log", @"scripts\autosave.luau" })
                    Touch(Path.Combine(old, f), "vise's", 0);
                Touch(Path.Combine(old, "vise.ini"), "[vise]\ntick_hz = 30\n", 0);
                Touch(Path.Combine(old, @"scripts\trainer.luau"), "-- mine", 0);
                Touch(Path.Combine(old, @"scripts\lib\helpers.luau"), "-- mine", 0);
                Touch(Path.Combine(old, @"scripts\notes.txt"), "notes", 0);
                Touch(Path.Combine(old, @"mods\stream\car.ytd"), "mod", 0);
                Touch(Path.Combine(old, @"plugins\myplugin.asi"), "mine", 0);
                Touch(Path.Combine(old, @"plugins\disabled\other.asi"), "mine", 0);
                Touch(Path.Combine(old, @"plugins\vise-menu-settings.json"), "{}", 0);
                Touch(Path.Combine(here, "vise.ini"), "[vise]\ntick_hz = 60\n", 0);
                Touch(Path.Combine(here, @"scripts\autosave.luau"), "-- ours", 0);
                Touch(Path.Combine(here, @"plugins\disabled\myplugin.asi"), "mine, off here", 0);
                Same("vise: the player's files from an older folder", string.Join(" ", CarryOver.ViseFiles(old, here).ToArray()),
                    @"mods\stream\car.ytd plugins\disabled\other.asi plugins\vise-menu-settings.json scripts\lib\helpers.luau scripts\trainer.luau vise.ini");
                File.WriteAllText(Path.Combine(here, "vise.ini"), "[vise]\ntick_hz = 30\n");
                Same("vise: the same vise.ini is not brought", CarryOver.ViseFiles(old, here).Contains("vise.ini").ToString(), "False");
                Same("vise: no VISE there", CarryOver.ViseFiles(Path.Combine(dir, "none"), here).Count.ToString(), "0");
            }
            finally { Directory.Delete(dir, true); }
        }
    }
}
