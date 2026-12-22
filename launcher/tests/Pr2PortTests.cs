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
        // A row written out in full (`Setting { key: ..., choices: ... }`, as Reflex) gives its own list.
        static string PlayerList(string rs, string key)
        {
            Match m = Regex.Match(rs, "(?:untested|console_field)\\(\"" + key + "\",[^\n]*?Kind::\\w+, (\\w+), When");
            if (m.Success) return Regex.Match(rs, "const " + m.Groups[1].Value + ": &\\[Choice\\] = &\\[(.*?)\\];").Groups[1].Value;
            Match full = Regex.Match(rs, "Setting \\{\\s*key: \"" + key + "\",[^}]*?choices: &\\[(.*?)\\],\\s*\n");
            return full.Success ? full.Groups[1].Value : "";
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
                    Same("preset " + p.Id + ": " + r[0] + " = " + r[1] + " is offered to players", o.Has(r[1]).ToString(), "True");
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
            // The console buttons write the consoles' own soft shadows (High on every console, RC6 owner 12-20); "default"
            // would run larp's Low, the dilih button's alone.
            Same("preset series-x", all(x), "console=series-x,textures=full,raytracing=auto;global_illumination_quality=default,shadow_soft_shadows=high");
            Same("preset series-s", all(s), "console=series-s,textures=full,raytracing=auto;global_illumination_quality=default,shadow_soft_shadows=high");
            Same("presets: console soft shadows are the consoles' own", Regex.IsMatch(rs, "key: \"shadow_soft_shadows\",\\s*series_s: 2.0,\\s*series_x: 2.0").ToString(), "True");
            // PS5 Pro: Series X plus GI High, the structures Ultra, distant-light shadows on, soft shadows High; sun and lamp
            // shadows stay Low (held: known issues above).
            Same("preset ps5pro", all(pro), "console=series-x,textures=full,raytracing=ultra;global_illumination_quality=high,shadow_soft_shadows=high");
            Same("preset ps5pro: the Ray tracing row's Ultra", string.Join(",", rays.Inis) + "=" + string.Join(",", rays.Presets[Array.IndexOf(rays.Values, "ultra")]),
                "rt_directional_shadows,rt_local_shadows,bvh_quality,rt_dynamic_shadows,rt_lod_light_shadows=low,low,ultra,on,on");
            // dilih: the settings the benches run (owner 12-13): each row at its default but
            // Upscaler quality (Quality; the row's default is Performance); Series X's GI, larp's Low soft shadows, Low
            // structures, Reflex at its default (off without frame generation).
            foreach (string[] r in dilih.Rows)
            {
                Opt o = Array.Find(opts, z => z.Key == r[0]);
                if (o != null && r[0] != "console" && r[0] != "textures" && r[0] != "upscaler_mode") Same("preset dilih: " + r[0] + " is its default", r[1], o.Otherwise);
            }
            Same("preset dilih: console and textures as the defaults", Array.Find(opts, o => o.Key == "console").Otherwise + " " + Array.Find(opts, o => o.Key == "textures").Otherwise, "series-x full");
            Same("preset dilih", all(dilih), "console=series-x,textures=full,raytracing=auto,pacing=off,upscaler_mode=quality,sharpening=off,rr=off,framegen=off;"
                + "global_illumination_quality=default,shadow_soft_shadows=low,bvh_quality=low,reflex=default");
            // The bench's settings.ini, key by key: Quality upscaling, no sharpening, Ray Reconstruction, Reflex or frame
            // generation, full textures, GI Medium (Series X's own), Low structures and soft shadows.
            Func<string, string> dRow = k => Array.Find(dilih.Rows, r => r[0] == k)[1];
            Func<string, string> dKey = k => Array.Find(dilih.Ini, r => r[0] == k)[1];
            Same("preset dilih: the bench's settings", dRow("upscaler_mode") + " " + Array.Find(opts, o => o.Key == "sharpening").Ini + "=" + dRow("sharpening") + " rr=" + dRow("rr")
                + " fg=" + dRow("framegen") + " " + dRow("textures") + " " + dKey("bvh_quality") + " " + dKey("shadow_soft_shadows"),
                "quality upscaler_sharpening=off rr=off fg=off full low low");
            Same("preset dilih: Reflex's default is off without frame generation", Regex.IsMatch(rs, "Target::Reflex => Some\\(\"off; on with frame generation\"\\)").ToString(), "True");
            Same("preset dilih: help", dilih.Help, "dilih: the settings dilih-stable is tested and tuned with on our PCs (Quality upscaling, Low soft shadows and ray-tracing structures).");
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
            // Console exact whatever the card (1.4, owner 12-12): the System tab's Texture detail check recommends instead.
            Same("presets: Series S's textures whatever the card", tex(s, 5.99) + "|" + tex(s, 7.99) + "|" + tex(s, 0) + "|" + tex(x, 5.99), "full|full|full|full");
            // Apply: the rows set, the keys without a row written into settings.ini, the preset remembered and found again.
            string dir = Temp("presets"), ini = Path.Combine(dir, "settings.ini");
            try
            {
                File.WriteAllText(ini, "[picture]\nframe_rate = 60\nshadow_soft_shadows = high\n");
                Store st = new Store();
                string said = ConsolePresets.Apply(st, pro, 15.9, ini);
                Dictionary<string, string> file = GameIni.Read(ini);
                Same("presets: PS5 Pro applied", st.Get("console", "") + " " + st.Get("raytracing", "") + " " + st.Get(ConsolePresets.Key, "") + " " + file["global_illumination_quality"]
                    + " " + (file.ContainsKey("shadow_soft_shadows") ? file["shadow_soft_shadows"] : "-") + " " + file["frame_rate"], "series-x ultra ps5pro high high 60");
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

            // The update check at start is asked once (owner 12-12; AGENTS.md: no network access without consent): no
            // request before a Yes, an existing answer is kept, LARP_LAUNCHER_NO_UPDATE_CHECK=1 holds it off and asks nothing.
            Opt upd = Array.Find(opts, o => o.Key == "update_check");
            Same("update check: a row, off until asked", upd == null ? "(none)" : upd.Otherwise + " " + upd.Group, "off Game");
            string was = Environment.GetEnvironmentVariable("LARP_LAUNCHER_NO_UPDATE_CHECK");
            Environment.SetEnvironmentVariable("LARP_LAUNCHER_NO_UPDATE_CHECK", null);
            string free = Updates.Wanted(new Store()) + " " + Updates.Wanted(Stored("update_check", "on")) + " " + Updates.Wanted(Stored("update_check", "off"));
            string asked = Updates.Unanswered(new Store()) + " " + Updates.Unanswered(Stored("update_check", "on")) + " " + Updates.Unanswered(Stored("update_check", "off"));
            Store yes = new Store(), no = new Store(), closed = new Store();
            Updates.Answer(yes, 0); Updates.Answer(no, 1); Updates.Answer(closed, -1);
            string answers = yes.Get("update_check", "") + " " + no.Get("update_check", "") + " " + closed.Get("update_check", "");
            Environment.SetEnvironmentVariable("LARP_LAUNCHER_NO_UPDATE_CHECK", "1");
            string held = Updates.Wanted(Stored("update_check", "on")) + " " + Updates.Unanswered(new Store());
            Environment.SetEnvironmentVariable("LARP_LAUNCHER_NO_UPDATE_CHECK", was);
            Same("update check: at start", free + " | " + asked + " | " + answers + " | " + held, "False True False | True False False | on off off | False False");
            // The banner: its lines, Later hides only that version.
            Updates.Release rel = new Updates.Release { Version = "9.1", ZipSize = 412L * 1024 * 1024, SumsUrl = "x" };
            Same("update banner: lines", UpdateBanner.Title(rel) + " | " + UpdateBanner.Detail(rel, "1.4.0") + " | " + UpdateBanner.Detail(new Updates.Release { Version = "9.1" }, "1.4.0"),
                "dilih-stable 9.1 is available | Installed 1.4.0 · 412 MB · Checked against SHA256SUMS before install | Installed 1.4.0 · No SHA256SUMS on GitHub: the update will be refused");
            Same("update banner: Later", UpdateBanner.Shows(new Store(), rel) + " " + UpdateBanner.Shows(Stored(UpdateBanner.LaterKey, "9.1"), rel) + " " + UpdateBanner.Shows(Stored(UpdateBanner.LaterKey, "9.0"), rel)
                + " " + UpdateBanner.Shows(new Store(), new Updates.Release { Version = "0.9" }) + " " + UpdateBanner.Bytes(1610612736L), "True False True False 1.5 GB");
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
            Same("place: 1366x768", rect(Placement.Default(small, layout, least)), "215,55 936x618");
            // 150% on the same screen: the layout is wider than 85%: 85% of the working area, the tabs scroll.
            System.Drawing.Size big = new System.Drawing.Size(1404, 1198), bigLeast = new System.Drawing.Size(1161, 618);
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
            // 1.4 layout pass: held to the display it is on (moved, shrunk, at least the minimum), dropped only when off all.
            Same("place: off every display", (Placement.Restore("3000,50,936,800", 1f, works, least) == null).ToString(), "True");
            Same("place: partly off, moved on", rect(Placement.Restore("-10,50,936,800", 1f, works, least).Value) + " " + rect(Placement.Restore("2000,900,936,800", 1f, works, least).Value), "0,50 936x800 1624,600 936x800");
            Same("place: larger than the display, shrunk", rect(Placement.Restore("0,0,2000,1200", 1.5f, works, least).Value), "0,0 2560x1400");
            Same("place: under the minimum, grown", rect(Placement.Restore("10,10,500,400", 1f, works, least).Value), "10,10 936x519");
            Same("place: not a place", (Placement.Restore("", 1f, works, least) == null) + " " + (Placement.Restore("a,b,c,d", 1f, works, least) == null), "True True");
        }
    }
}
