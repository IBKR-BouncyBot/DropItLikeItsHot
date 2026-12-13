// The first start of 1.4 over an older launcher's settings, as the window runs it (Shell.cs, MainForm, before Build):
// owner 12-12, "1.4 must keep the player's 1.3.2 settings": only a 30 fps cap becomes 60. And a fresh install starts
// with Developer mode off (owner 12-12: "make sure dev mode is off by default"). Synthetic values only.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace Larp
{
    static partial class LauncherTests
    {
        // The calls the window makes at its start, with the install's data folder `install` (null: none) and the user
        // folder's data `data`; the settings.ini Pull and Push use. The card is given (no lookup).
        static string FirstStart(Store store, Opt[] opts, string install, string data, string card)
        {
            string ini = Path.Combine(Path.Combine(data, Settings.TitleId), "settings.ini");
            ConsolePresets.FirstRun(store, File.Exists(ini));
            Seed.Data(install, data, Seed.BuiltInIni());
            Settings.Pull(store, opts, ini);
            Defaults.ResetOnce(store, opts);
            Coherent.Fix(store, card);
            Settings.Hold(opts, store);
            store.Save();
            Settings.Push(store, opts, ini);
            return ini;
        }

        static string IniValue(string ini, string key)
        {
            Dictionary<string, string> d = GameIni.Read(ini);
            string v;
            return d.TryGetValue(key, out v) ? v : "(none)";
        }

        static void UpgradeTests(Opt[] opts)
        {
            const string card = "NVIDIA GeForce RTX 5080";   // a 16 GB card
            string top = Temp("upgrade");
            try
            {
                // ---- 1.3.2's launcher.ini and its install's settings.ini, carried into 1.4 ----
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }
                string old = Path.Combine(top, "larp-launcher"), install = Path.Combine(top, @"install\data"), data = Path.Combine(top, @"user\data");
                Directory.CreateDirectory(old);
                File.WriteAllLines(Path.Combine(old, "launcher.ini"), new string[] {
                    @"extra=LARP_TEST_ONE=1 LARP_TEST_TWO=1\nDEV=1\nLARP_RT_CLARITY=crisp",
                    "fps=30", "framegen=off", "game_exe=X:\\\\game\\\\game.exe", "hw_signature=" + card + "|15.9|1440|32|16",
                    "raytracing=custom", "resolution=2560x1440", "synced=1", "textures=1 level down", "tier_chosen=kept",
                    "upscaler=dlss", "upscaler_mode=balanced" }, new UTF8Encoding(false));
                Directory.CreateDirectory(Path.Combine(install, Settings.TitleId));
                File.WriteAllText(Path.Combine(Path.Combine(install, Settings.TitleId), "settings.ini"),
                    "[picture]\r\nframe_rate = 30\r\nupscaler = dlss\r\nupscaler_mode = balanced\r\ntexture_detail = 1 level down\r\n", new UTF8Encoding(false));
                Same("upgrade 1.3.2: launcher.ini carried over", Store.CarryFrom(old, Store.Dir).ToString(), "True");
                Store store = Store.Load();
                string ini = FirstStart(store, opts, install, data, card);
                Store again = Store.Load();
                string extra = again.Get("extra", "").Replace("\n", "|");
                Same("upgrade 1.3.2: settings kept, 30 fps -> 60", again.Get("textures", "") + " / " + again.Get("upscaler_mode", "") + " / " + again.Get("fps", "") + " / " + extra,
                    "1 level down / balanced / 60 / LARP_TEST_ONE=1 LARP_TEST_TWO=1|DEV=1|LARP_RT_CLARITY=crisp");
                Same("upgrade 1.3.2: settings.ini kept, 30 fps -> 60", IniValue(ini, "texture_detail") + " / " + IniValue(ini, "upscaler_mode") + " / " + IniValue(ini, "frame_rate"),
                    "1 level down / balanced / 60");
                Same("upgrade 1.3.2: Developer mode kept, the run gets it", Settings.Dev(again) + " " + Env(again, opts).Contains("LARP_DEV=1"), "True True");
                Same("upgrade 1.3.2: the note says the cap alone", Defaults.Note(again), "Frame rate cap: 30 fps \u2192 60 fps");
                // The next start: nothing changes again.
                FirstStart(again, opts, install, data, card);
                Store third = Store.Load();
                Same("upgrade 1.3.2: the next start keeps them", third.Get("textures", "") + " / " + third.Get("upscaler_mode", "") + " / " + third.Get("fps", "") + " / " + Settings.Dev(third),
                    "1 level down / balanced / 60 / True");
                // A cap the player chose other than 30 is theirs.
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }
                Store other = Stored("synced", "1", "fps", "300", "upscaler_mode", "quality");
                Defaults.ResetOnce(other, opts);
                Same("upgrade 1.3.2: a 300 fps cap and Quality stay", other.Get("fps", "") + " " + other.Get("upscaler_mode", ""), "300 quality");

                // ---- a fresh install: no launcher.ini, no settings.ini anywhere: Developer mode off ----
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }
                string freshData = Path.Combine(top, @"fresh\data");
                Store fresh = Store.Load();
                string freshIni = FirstStart(fresh, opts, null, freshData, card);
                Store freshAgain = Store.Load();
                Same("fresh install: Developer mode off", Settings.Dev(freshAgain) + " " + (Settings.FurtherOn(freshAgain, "DEV") == null) + " " + Env(freshAgain, opts).Contains("LARP_DEV"), "False True False");
                Same("fresh install: no held row offered", Array.Exists(opts, o => o.Held != null && o.Disabled == null).ToString(), "False");
                string written = File.ReadAllText(freshIni);
                Same("fresh install: settings.ini has no DEV", (written.IndexOf("LARP_DEV", StringComparison.OrdinalIgnoreCase) < 0 && !System.Text.RegularExpressions.Regex.IsMatch(written, @"(?im)^\s*dev\s*=")).ToString(), "True");
                Same("fresh install: the built-in settings.ini has no DEV", ((Seed.BuiltInIni() ?? "").IndexOf("LARP_DEV", StringComparison.OrdinalIgnoreCase) < 0).ToString(), "True");
            }
            finally
            {
                Settings.Hold(opts, new Store());   // the held rows as a player's run has them, for any test after
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }
                try { Directory.Delete(top, true); } catch (IOException) { }
            }
        }
    }
}
