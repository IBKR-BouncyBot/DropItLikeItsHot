// The rename to dilih-stable (1.4): the new names, and the old ones still taken (releases named larp-dilih, installs
// with larp-launcher.exe, the launcher's settings in %LOCALAPPDATA%\larp-launcher).
using System;
using System.IO;

namespace Larp
{
    static partial class LauncherTests
    {
        static void NameTests()
        {
            // Releases: a dilih-stable zip first, else a larp-dilih one (the releases before 1.4), else the first.
            string url = "https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4/";
            Func<string[], string> zip = names =>
            {
                string json = "{\"tag_name\": \"v1.4\", \"assets\": [";
                foreach (string n in names) json += " {\"browser_download_url\": \"" + url + n + "\"},";
                return Updates.Parse(json + " {\"browser_download_url\": \"" + url + "SHA256SUMS\"} ] }").Zip;
            };
            Same("names: release zip", zip(new[] { "x.zip", "larp-dilih-1.4.zip", "dilih-stable-1.4.zip" }) + " " + zip(new[] { "dilih-stable-1.4.zip", "larp-dilih-1.4.zip" })
                + " " + zip(new[] { "x.zip", "larp-dilih-1.3.zip" }) + " " + zip(new[] { "x.zip", "y.zip" }), "dilih-stable-1.4.zip dilih-stable-1.4.zip larp-dilih-1.3.zip x.zip");
            Same("names: launchers, newest first", string.Join(" ", Updates.LauncherNames), "dilih-stable.exe larp-launcher.exe");

            string top = Temp("names");
            try
            {
                // An install: the new launcher, the old one, or larp.exe in bin\.
                string a = Path.Combine(top, "a"), b = Path.Combine(top, "b"), c = Path.Combine(top, "c"), d = Path.Combine(top, "d");
                Touch(Path.Combine(a, "dilih-stable.exe"), "", 0);
                Touch(Path.Combine(b, "larp-launcher.exe"), "", 0);
                Touch(Path.Combine(c, @"bin\larp.exe"), "", 0);
                Directory.CreateDirectory(d);
                Same("names: installs", CarryOver.IsInstall(a) + " " + CarryOver.IsInstall(b) + " " + CarryOver.IsInstall(c) + " " + CarryOver.IsInstall(d), "True True True False");
                // BUILD.txt's package name, in bin\ (1.4) or beside the launcher (before).
                Touch(Path.Combine(a, @"bin\BUILD.txt"), "dilih-stable 1.4, package dilih-stable-1.4-1a2b3c4d5\r\nBuilt ...", 0);
                Touch(Path.Combine(b, "BUILD.txt"), "larp-dilih tester package larp-dilih-9f8e7d6c5\r\n", 0);
                Same("names: version", CarryOver.Version(a) + " / " + CarryOver.Version(b), "dilih-stable-1.4-1a2b3c4d5 / larp-dilih-9f8e7d6c5");
                // Either launcher is refused as the game.
                Same("names: launchers are not the game", (GameFinder.Refuse(@"X:\a\dilih-stable.exe", null) != null) + " " + (GameFinder.Refuse(@"X:\a\larp-launcher.exe", null) != null), "True True");

                // The launcher's settings: copied once from the old folder, checked, the old folder left as it was.
                string old = Path.Combine(top, "larp-launcher"), now = Path.Combine(top, @"dilih-stable\launcher");
                Touch(Path.Combine(old, "launcher.ini"), "game_exe=X:\\\\game\\\\game.exe\nupscaler=fsr\n", 0);
                Touch(Path.Combine(old, @"backups\saves-20261201-1200\0009000000000001\slot"), "save", 0);
                Touch(Path.Combine(old, @"logs\larp-1.log"), "log", 0);
                Same("names: launcher folder copied", Store.CarryFrom(old, now) + " " + File.ReadAllText(Path.Combine(now, "launcher.ini")).Contains("upscaler=fsr")
                    + " " + File.Exists(Path.Combine(now, @"backups\saves-20261201-1200\0009000000000001\slot")) + " " + Directory.Exists(Path.Combine(now, "logs"))
                    + " " + File.Exists(Path.Combine(old, "launcher.ini")) + " " + File.Exists(Path.Combine(old, @"backups\saves-20261201-1200\0009000000000001\slot")), "True True True False True True");
                File.WriteAllText(Path.Combine(old, "launcher.ini"), "upscaler=dlss\n");
                Same("names: launcher folder copied once, never over", Store.CarryFrom(old, now) + " " + File.ReadAllText(Path.Combine(now, "launcher.ini")).Contains("upscaler=fsr"), "False True");
                Same("names: nothing to copy", Store.CarryFrom(Path.Combine(top, "none"), Path.Combine(top, "fresh")) + " " + Directory.Exists(Path.Combine(top, "fresh")), "False False");
                // A copy that differs is refused, and nothing is left at its place.
                string bad = "no";
                try { Seed.CopyChecked(Path.Combine(old, "launcher.ini"), Path.Combine(now, "launcher.ini")); }
                catch (IOException) { bad = "refused"; }
                Same("names: never overwritten", bad + " " + File.ReadAllText(Path.Combine(now, "launcher.ini")).Contains("upscaler=fsr"), "refused True");
            }
            finally { Directory.Delete(top, true); }
        }
    }
}
