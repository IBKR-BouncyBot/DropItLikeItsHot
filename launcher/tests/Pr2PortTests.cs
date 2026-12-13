// The console-defaults presets (ConsolePresets, 1.4: Nipeno's launcher 1.3.4 PR with the owner's 12-12 buttons: dilih,
// PlayStation 5, PS5 Pro), and the update check off by default. Every preset value is checked against larp-game's
// settings.rs: a value a player's run takes, never one of a known issue.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;

namespace Larp
{
    static partial class LauncherTests
    {
        // The texts a player's run takes for settings.ini key `key` (settings.rs: the list its row names), empty if none.
        static string PlayerList(string rs, string key)
        {
            Match m = Regex.Match(rs, "(?:untested|console_field)\\(\"" + key + "\",[^\n]*?Kind::\\w+, (\\w+), When");
            return m.Success ? Regex.Match(rs, "const " + m.Groups[1].Value + ": &\\[Choice\\] = &\\[(.*?)\\];").Groups[1].Value : "";
        }

        static void ConsolePresetTests(Opt[] opts, string repo)
        {
            string rs = File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs"));
            Same("presets: the buttons, in order", string.Join("|", Array.ConvertAll(ConsolePresets.All, p => p.Id + "=" + p.Label)),
                "series-s=Series S|series-x=Series X|dilih=dilih|ps5=PlayStation 5|ps5pro=PS5 Pro");
            Opt rays = Array.Find(opts, o => o.Key == "raytracing");
            foreach (ConsolePreset p in ConsolePresets.All)
            {
                // Each row value: a row of the launcher, a value of its list a player is offered.
                foreach (string[] r in p.Rows)
                {
                    Opt o = Array.Find(opts, y => y.Key == r[0]);
                    Same("preset " + p.Id + ": " + r[0] + " is a row", (o != null).ToString(), "True");
                    if (o == null) continue;
                    Same("preset " + p.Id + ": " + r[0] + " = " + r[1] + " is offered to players", (o.Has(r[1]) && o.Offers(r[1], false) && !o.Locked).ToString(), "True");
                }
                // Every settings.ini key it sets, through the Ray tracing row's preset or its own Ini: a text a player's run
                // takes (or default), never in a known issue's range.
                List<string[]> keys = new List<string[]>(p.Ini);
                string[] rt = Array.Find(p.Rows, r => r[0] == "raytracing");
                string[] texts = rays.Presets[Array.IndexOf(rays.Values, rt[1])];
                for (int k = 0; k < rays.Inis.Length; k++) keys.Add(new string[] { rays.Inis[k], texts[k] });
                foreach (string[] k in keys)
                {
                    string list = PlayerList(rs, k[0]);
                    Same("preset " + p.Id + ": " + k[0] + " is a settings.ini key", (list.Length > 0).ToString(), "True");
                    Same("preset " + p.Id + ": " + k[0] + " = " + k[1] + " is a player's value", (k[1] == "default" || list.Contains("c(\"" + k[1] + "\"")).ToString(), "True");
                    Same("preset " + p.Id + ": " + k[0] + " = " + k[1] + " is no known issue's", RenderMarks.Known(k[0], k[1]).ToString(), "False");
                }
                Same("preset " + p.Id + ": help", (p.Help.Length > 0 && !p.Help.ToLowerInvariant().Contains("estimate")).ToString(), "True");
            }
            ConsolePreset s = ConsolePresets.Find("series-s"), x = ConsolePresets.Find("series-x"), dilih = ConsolePresets.Find("dilih"),
                ps5 = ConsolePresets.Find("ps5"), pro = ConsolePresets.Find("ps5pro");
            Func<ConsolePreset, string> all = p => string.Join(",", Array.ConvertAll(p.Rows, r => r[0] + "=" + r[1])) + ";" + string.Join(",", Array.ConvertAll(p.Ini, r => r[0] + "=" + r[1]));
            // PlayStation 5: Series X's values exactly.
            Same("preset ps5 = series-x", all(ps5), all(x));
            Same("preset series-x", all(x), "console=series-x,textures=full,raytracing=auto;global_illumination_quality=default,shadow_soft_shadows=default");
            Same("preset series-s", all(s), "console=series-s,textures=1 level down,raytracing=auto;global_illumination_quality=default,shadow_soft_shadows=default");
            // PS5 Pro: Series X plus GI High, the structures Ultra, distant-light shadows on; sun and lamp shadows and soft
            // shadows stay Low (held, or larp's default: known issues above).
            Same("preset ps5pro", all(pro), "console=series-x,textures=full,raytracing=ultra;global_illumination_quality=high,shadow_soft_shadows=default");
            Same("preset ps5pro: the Ray tracing row's Ultra", string.Join(",", rays.Inis) + "=" + string.Join(",", rays.Presets[Array.IndexOf(rays.Values, "ultra")]),
                "rt_directional_shadows,rt_local_shadows,bvh_quality,rt_dynamic_shadows,rt_lod_light_shadows=low,low,ultra,on,on");
            // dilih: 1.4's defaults, which the releases are tested and tuned with (each row at its default, every key default:
            // the console's own, larp's Low soft shadows, Series X's High structures).
            foreach (string[] r in dilih.Rows)
            {
                Opt o = Array.Find(opts, z => z.Key == r[0]);
                if (o != null && r[0] != "console" && r[0] != "textures") Same("preset dilih: " + r[0] + " is its default", r[1], o.Otherwise);
            }
            Same("preset dilih: console and textures as the defaults", Array.Find(opts, o => o.Key == "console").Otherwise + " " + Array.Find(opts, o => o.Key == "textures").Otherwise, "series-x full");
            Same("preset dilih: settings.ini keys (default, default, Low structures)", string.Join(",", Array.ConvertAll(dilih.Ini, r => r[0] + "=" + r[1])), "global_illumination_quality=default,shadow_soft_shadows=default,bvh_quality=low");
            Same("preset dilih: help", dilih.Help, "dilih: the settings dilih-stable is tested and tuned with on our PCs (Low ray-tracing structures).");
            Same("preset dilih: larp's soft shadows Low and Series X's High structures", Regex.IsMatch(rs, "key: \"shadow_soft_shadows\",\\s*series_s: 2.0,\\s*series_x: 2.0,\\s*larp: Some\\(0.0\\)").ToString()
                + " " + Regex.IsMatch(rs, "key: \"bvh_quality\", series_s: 0.0, series_x: 2.0, larp: None").ToString(), "True True");
            foreach (ConsolePreset p in new ConsolePreset[] { ps5, pro })
            {
                Same("preset " + p.Id + ": from a datamine", p.Help.StartsWith("From a datamine of the console versions' settings.").ToString(), "True");
                Same("preset " + p.Id + ": lamp shadows line", p.Help.Contains("PS5 Pro also ray-traces lamp shadows; dilih-stable keeps them Low until #244 is fixed.").ToString(), "True");
            }
            // The console that matches the card (picked first): laptops and cards under 9.5 GB the Series S.
            Same("presets: for the card", ConsolePresets.ForCard("NVIDIA GeForce RTX 4060 Laptop GPU", 7.99) + " " + ConsolePresets.ForCard("NVIDIA GeForce RTX 4060", 7.99)
                + " " + ConsolePresets.ForCard("NVIDIA GeForce RTX 3080", 9.99) + " " + ConsolePresets.ForCard("NVIDIA GeForce RTX 5080", 15.9) + " " + ConsolePresets.ForCard(null, 0)
                + " " + ConsolePresets.ForCard("NVIDIA GeForce RTX 5090 Laptop GPU", 23.9), "series-s series-s series-x series-x series-x series-s");
            Func<ConsolePreset, double, string> tex = (p, gb) => ConsolePresets.Rows(p, gb).Find(r => r.Key == "textures").Value;
            Same("presets: Series S's textures by the card", tex(s, 5.99) + "|" + tex(s, 7.99) + "|" + tex(s, 0) + "|" + tex(x, 5.99), "2 levels down|1 level down|1 level down|full");
            // Apply: the rows set, the keys without a row written into settings.ini, the preset remembered and found again.
            string dir = Temp("presets"), ini = Path.Combine(dir, "settings.ini");
            try
            {
                File.WriteAllText(ini, "[picture]\nframe_rate = 60\nshadow_soft_shadows = high\n");
                Store st = new Store();
                string said = ConsolePresets.Apply(st, pro, 15.9, ini);
                Dictionary<string, string> file = GameIni.Read(ini);
                Same("presets: PS5 Pro applied", st.Get("console", "") + " " + st.Get("raytracing", "") + " " + st.Get(ConsolePresets.Key, "") + " " + file["global_illumination_quality"]
                    + " " + file.ContainsKey("shadow_soft_shadows") + " " + file["frame_rate"], "series-x ultra ps5pro high False 60");
                Same("presets: said", said, "Console defaults: PS5 Pro. Each setting can still be changed in the lists.");
                Same("presets: PS5 Pro is current", (ConsolePresets.Current(st, opts, 15.9, ini) ?? new ConsolePreset { Id = "none" }).Id, "ps5pro");
                ConsolePresets.Apply(st, x, 15.9, ini);
                Same("presets: Series X takes PS5 Pro's GI out", GameIni.Read(ini).ContainsKey("global_illumination_quality") + " " + st.Get("raytracing", ""), "False auto");
                // Series X and PlayStation 5 are the same values: the first in the table is the one named.
                Same("presets: Series X is current", (ConsolePresets.Current(st, opts, 15.9, ini) ?? new ConsolePreset { Id = "none" }).Id, "series-x");
            }
            finally { Directory.Delete(dir, true); }
            // The first start asks only a player with nothing from before.
            Store fresh = new Store();
            Same("presets: first run, fresh", ConsolePresets.FirstRun(fresh, false).ToString(), "True");
            Store old = Stored("game_exe", @"C:\g\game.exe");
            Same("presets: first run, a player from before", ConsolePresets.FirstRun(old, false) + " " + old.Get(ConsolePresets.Key, ""), "False kept");
            Same("presets: first run, a settings.ini", ConsolePresets.FirstRun(new Store(), true).ToString(), "False");
            Same("presets: answered once", ConsolePresets.FirstRun(Stored(ConsolePresets.Key, "dilih"), false).ToString(), "False");

            // The update check at start is off by default (AGENTS.md: no network without a button press); the row turns it on.
            Opt upd = Array.Find(opts, o => o.Key == "update_check");
            Same("update check: a row, off by default", upd == null ? "(none)" : upd.Otherwise + " " + upd.Group, "off Game");
            Same("update check: at start", Updates.Wanted(new Store()) + " " + Updates.Wanted(Stored("update_check", "on")) + " " + Updates.Wanted(Stored("update_check", "off")), "False True False");
        }
        // The PR's fixes that applied here: --print-env writes nothing (the haptics carry-over read only); the first
        // Prepare after a new version or a Bring over makes what you use first (--used-only), the button's never.
        static void Pr2FixTests()
        {
            Opt[] opts = Settings.Options();
            string root = Temp("pr2fix");
            try
            {
                string data = Path.Combine(root, "data"), ini = Path.Combine(data, @"7952987A\settings.ini");
                Directory.CreateDirectory(Path.GetDirectoryName(ini));
                const string before = "[picture]\r\nds_haptics = off\r\nupscaler = fsr\r\n";
                File.WriteAllText(ini, before);
                DateTime at = File.GetLastWriteTimeUtc(ini);
                string said = Settings.Describe(Stored("data_dir", data), opts, Path.Combine(root, @"bin\larp.exe"));
                Same("print-env: settings.ini untouched", File.ReadAllText(ini) + " " + (File.GetLastWriteTimeUtc(ini) == at), before + " True");
                Same("print-env: says what Play would write", said.Contains("ds_haptics = on").ToString(), "True");
            }
            finally { Directory.Delete(root, true); }
            Store s = new Store();
            Same("used first: not without a new version", Prepare.UsedFirst(s, true) + " " + Prepare.Args(true, Prepare.UsedFirst(s, true)), "False precompile --progress --if-needed");
            Prepare.UsedFirstNext(s);
            Same("used first: Play's, not the button's", Prepare.UsedFirst(s, true) + " " + Prepare.UsedFirst(s, false) + " " + Prepare.Args(true, true), "True False precompile --progress --if-needed --used-only");
            Prepare.Ended(s, 0, true);
            Same("used first: kept when cancelled", Prepare.UsedFirst(s, true).ToString(), "True");
            Prepare.Ended(s, 3, false);
            Same("used first: kept when it failed", Prepare.UsedFirst(s, true).ToString(), "True");
            Prepare.Ended(s, 0, false);
            Same("used first: cleared once one ends whole", Prepare.UsedFirst(s, true).ToString(), "False");
        }

        // Where the window opens (Placement, from Nipeno's launcher 1.3.4 PR; its tests as they were).
        static void PlacementTests()
        {
            Func<System.Drawing.Rectangle, string> rect = r => r.X + "," + r.Y + " " + r.Width + "x" + r.Height;
            System.Drawing.Size layout = new System.Drawing.Size(936, 799), least = new System.Drawing.Size(936, 519);
            // 1920x1040 at 100%: the whole layout, centred.
            Same("place: a 1080p screen", rect(Placement.Default(new System.Drawing.Rectangle(0, 0, 1920, 1040), layout, least)), "492,120 936x799");
            // 1366x728 (a 1366x768 laptop): 85% of its height, the full width (the cards' column).
            System.Drawing.Rectangle small = new System.Drawing.Rectangle(0, 0, 1366, 728);
            Same("place: 1366x768", rect(Placement.Default(small, layout, Placement.Least(least, small))), "215,55 936x618");
            // 150% on the same screen: the layout is wider than 85%: 85% of the working area, the tabs scroll.
            System.Drawing.Size big = new System.Drawing.Size(1404, 1198), bigLeast = Placement.Least(new System.Drawing.Size(1404, 750), small);
            Same("place: 150% on 1366x768", rect(Placement.Default(small, big, bigLeast)) + " " + bigLeast.Width + "x" + bigLeast.Height, "102,55 1161x618 1161x618");
            // A 4K screen at 200%: the layout at 2x fits.
            Same("place: 4K at 200%", rect(Placement.Default(new System.Drawing.Rectangle(0, 0, 3840, 2100), new System.Drawing.Size(1856, 1558), new System.Drawing.Size(1856, 1000))), "992,271 1856x1558");
            // A second display to the left.
            Same("place: on a display left of the main one", rect(Placement.Default(new System.Drawing.Rectangle(-1920, 0, 1920, 1040), layout, least)), "-1428,120 936x799");
            string saved = Placement.Save(new System.Drawing.Rectangle(100, 50, 1404, 1200), 1.5f);
            Same("place: saved in layout pixels", saved, "100,50,936,800");
            System.Drawing.Rectangle[] works = { new System.Drawing.Rectangle(0, 0, 2560, 1400) };
            System.Drawing.Rectangle? back = Placement.Restore(saved, 1.5f, works, least);
            Same("place: restored at its scale", back == null ? "null" : rect(back.Value), "100,50 1404x1200");
            Same("place: restored at another scale", rect(Placement.Restore(saved, 1f, works, least).Value), "100,50 936x800");
            Same("place: off every display", (Placement.Restore("3000,50,936,800", 1f, works, least) == null) + " " + (Placement.Restore("-10,50,936,800", 1f, works, least) == null), "True True");
            Same("place: under the minimum", (Placement.Restore("10,10,500,400", 1f, works, least) == null).ToString(), "True");
            Same("place: not a place", (Placement.Restore("", 1f, works, least) == null) + " " + (Placement.Restore("a,b,c,d", 1f, works, least) == null), "True True");
        }
    }
}
