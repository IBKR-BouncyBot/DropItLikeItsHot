// The launcher's logic, without its windows and without starting anything: the settings-for-this-PC rules
// (Recommended.For), every row against larp's own source (its settings.ini values and the variables larp
// reads), what a run is given (Settings.Environment_, Arguments) and the game's settings.ini (GameIni, Pull,
// Push). Run by scripts\test-launcher.ps1 with the repository's folder; exit code 1 on a failure.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

namespace Larp
{
    static partial class LauncherTests
    {
        static int fails;

        static void Same(string what, string got, string want)
        {
            if (got == want) return;
            fails++;
            Console.WriteLine("FAIL " + what + "\n got  " + got + "\n want " + want);
        }

        static void Check(string card, double vram, double ram, int threads, int height, string want)
        {
            StringBuilder got = new StringBuilder();
            foreach (KeyValuePair<string, string> p in Recommended.For(card, vram, ram, threads, height)) got.Append(p.Key + "=" + p.Value + " ");
            Same(card ?? "no card", got.ToString().Trim(), want);
        }

        // A run's variables that come from rows or Further switches (not the folders), sorted.
        static string Env(Store s, Opt[] opts)
        {
            List<string> parts = new List<string>();
            foreach (KeyValuePair<string, string> p in Settings.Environment_(s, opts, @"X:\pkg\bin\larp.exe"))
                if (p.Key != "LARP_CACHE_DIR" && p.Key != "LARP_DATA_DIR" && p.Key != "LARP_VERSION" && p.Key != "LARP_LOG_DIR") parts.Add(p.Key + "=" + p.Value);
            parts.Sort(StringComparer.Ordinal);
            return string.Join(" ", parts.ToArray());
        }

        static Store Stored(params string[] pairs)
        {
            Store s = new Store();
            for (int n = 0; n < pairs.Length; n += 2) s.Set(pairs[n], pairs[n + 1]);
            return s;
        }

        static string Git(string repo, string arguments)
        {
            try
            {
                ProcessStartInfo i = new ProcessStartInfo("git", arguments);
                i.WorkingDirectory = repo; i.UseShellExecute = false; i.CreateNoWindow = true; i.RedirectStandardOutput = true; i.RedirectStandardError = true;
                using (Process p = Process.Start(i))
                {
                    string said = p.StandardOutput.ReadToEnd();
                    p.WaitForExit();
                    return p.ExitCode == 0 ? said : "";
                }
            }
            catch (Exception) { return ""; }
        }

        // Every row offers what larp takes: the texts of its settings.ini key's choices, a variable larp reads.
        // larp is this tree's, and for a row another branch brings (until it is merged here) that branch's.
        // The render settings' warnings (RenderMarks): its table is larp-game's CONSOLE_DEFAULTS (values, larp's
        // defaults, known issues) with F10's labels; a marked value asks, an unmarked one does not.
        static void Marks(Opt[] opts, string repo)
        {
            string rs = File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs"));
            MatchCollection table = Regex.Matches(rs, "ConsoleDefault \\{\\s*key: \"(\\w+)\",\\s*series_s: ([\\d.]+),\\s*series_x: ([\\d.]+),\\s*larp: (?:None|Some\\(([\\d.]+)\\)),\\s*known: (?:None|Some\\(KnownIssue \\{ from: ([\\d.]+), issue: \"([^\"]*)\", what: \"([^\"]*)\" \\}\\))");
            Same("marks: every console default", table.Count.ToString(), RenderMarks.All.Length.ToString());
            Func<string, double> num = t => t.Length == 0 ? -1 : double.Parse(t, CultureInfo.InvariantCulture);
            foreach (Match m in table)
            {
                RenderMarks.Entry e = Array.Find(RenderMarks.All, x => x.Key == m.Groups[1].Value);
                Same("marks: " + m.Groups[1].Value + " in the launcher", (e != null).ToString(), "True");
                if (e == null) continue;
                Same("marks: " + e.Key + " as larp-game has it", e.S + " " + e.X + " " + e.Larp + " " + e.From + " " + (e.Issue ?? "") + "|" + (e.What ?? ""),
                    num(m.Groups[2].Value) + " " + num(m.Groups[3].Value) + " " + num(m.Groups[4].Value) + " " + num(m.Groups[5].Value) + " " + m.Groups[6].Value + "|" + m.Groups[7].Value);
                Same("marks: " + e.Key + "'s label is F10's", Regex.IsMatch(rs, "console_field\\(\"" + e.Key + "\", \"" + Regex.Escape(e.Label) + "\"").ToString(), "True");
            }
            // F10's question, word for word (larp-game settings.rs tests the same text).
            Same("marks: lamp shadows medium", RenderMarks.Warning(new Opt(Group.Picture, "t", "Ray-traced local shadows", "default", new string[] { "default", "medium" }, new string[] { "Default", "Medium" }, "") { Ini = "rt_local_shadows" }, "medium"),
                "Ray-traced local shadows medium: known issue, black 16 x 16 blocks in lamp shadows. Not a console default. Apply anyway?");
            // No issue number in any question (owner 1.3.4: the description names it).
            foreach (RenderMarks.Entry e in RenderMarks.All)
                foreach (string v in new string[] { "low", "medium", "high", "ultra", "ultra+", "off", "on" })
                    Same("marks: " + e.Key + " " + v + ": no issue number", ((RenderMarks.Why(e.Key, v) ?? "").Contains("#")).ToString(), "False");
            // Console tags where the consoles' defaults differ (larp-game ConsoleDefault::tag): the structures alone.
            Same("marks: structures low tag", RenderMarks.Tag("bvh_quality", "low") ?? "(none)", "Series S");
            Same("marks: structures high tag", RenderMarks.Tag("bvh_quality", "high") ?? "(none)", "Series X");
            Same("marks: structures medium tag", RenderMarks.Tag("bvh_quality", "medium") ?? "(none)", "(none)");
            Same("marks: soft shadows high tag", RenderMarks.Tag("shadow_soft_shadows", "high") ?? "(none)", "(none)");
            Same("marks: structures ultra+", RenderMarks.Warning(new Opt(Group.Picture, "t", "Ray-tracing structure quality", "default", new string[] { "default", "ultra+" }, new string[] { "Default", "Ultra+" }, "") { Ini = "bvh_quality" }, "ultra+"),
                "Ray-tracing structure quality ultra+: not a console default. Apply anyway?");
            // Unmarked: larp's default (soft shadows Low, 1.3 to 1.4 and again 1.4.1), a console's (soft shadows High), default.
            foreach (string[] k in new string[][] { new string[] { "shadow_soft_shadows", "low" }, new string[] { "shadow_soft_shadows", "high" }, new string[] { "bvh_quality", "high" }, new string[] { "rt_local_shadows", "default" } })
                Same("marks: " + k[0] + " " + k[1] + " asks nothing", RenderMarks.Why(k[0], k[1]) ?? "(none)", "(none)");
            Same("marks: soft shadows medium", RenderMarks.Why("shadow_soft_shadows", "medium") ?? "(none)", "Soft shadows medium: not a console default");
            // The Ray tracing row: Auto and Low ask nothing; Ultra, High and Medium name what they set.
            Opt rays = Array.Find(opts, o => o.Key == "raytracing");
            // The package's settings.ini (what a new user folder starts from) reads as Ray tracing Auto and larp's own
            // soft shadows (Low): each key at default (1.4; a written bvh_quality = low read as Custom, the structures Low
            // on Series X too).
            Dictionary<string, string> packaged = GameIni.Read(Path.Combine(repo, @"package\bin\defaults\7952987A\settings.ini"));
            foreach (string k in new List<string>(rays.Inis) { "shadow_soft_shadows" })
                Same("package settings.ini: " + k + " at default", packaged.ContainsKey(k) ? packaged[k] : "default", "default");
            Same("marks: ray tracing auto", RenderMarks.Warning(rays, "auto") ?? "(none)", "(none)");
            Same("marks: ray tracing low", RenderMarks.Warning(rays, "low") ?? "(none)", "(none)");
            Same("marks: ray tracing custom", RenderMarks.Warning(rays, "custom") ?? "(none)", "(none)");
            Same("marks: ray tracing ultra", RenderMarks.Warning(rays, "ultra"),
                "Ray tracing Ultra sets values the consoles don't use by default: Ray-tracing structure quality ultra: not a console default; Ray-traced distant lights on: not a console default. Apply anyway?");
            Same("marks: ray tracing high", RenderMarks.Warning(rays, "high"),
                "Ray tracing High sets values the consoles don't use by default: Ray-traced distant lights on: not a console default. Apply anyway?");
            Same("marks: ray tracing medium", RenderMarks.Warning(rays, "medium"),
                "Ray tracing Medium sets values the consoles don't use by default: Ray-tracing structure quality medium: not a console default. Apply anyway?");
        }

        static void Rows(Opt[] opts, string repo)
        {
            string[] branches = { "origin/feat/larp-screenfx", "origin/port/community-features", "origin/feat/larp-mfg" };
            List<string> settings = new List<string>(new string[] { File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs")) });
            foreach (string b in branches) settings.Add(Git(repo, "show " + b + ":crates/larp-game/src/settings.rs"));
            StringBuilder rust = new StringBuilder();
            foreach (string dir in new string[] { "crates", "apps" })
                foreach (string f in Directory.GetFiles(Path.Combine(repo, dir), "*.rs", SearchOption.AllDirectories)) rust.Append(File.ReadAllText(f));
            string all = rust.ToString();
            // No lock anywhere (the rework, owner 12-15: "remove all settings blockers"): settings.rs holds no value back
            // (HELD_BACK and its Low-only list are gone; sun and lamp shadows take the title's whole list), and no row
            // of the launcher is of one value.
            Same("settings.rs holds nothing back", Regex.IsMatch(settings[0], "HELD_BACK|QUALITY_LOW_ONLY|QUALITY_UP_TO_HIGH|TITLE_ONLY|fn all_choices").ToString(), "False");
            foreach (string key in new string[] { "rt_directional_shadows", "rt_local_shadows" })
                Same("settings.rs: " + key + " takes the title's whole list",
                    Regex.Match(settings[0], "console_field\\(\"" + key + "\",[^\n]*?Kind::\\w+, (\\w+), When").Groups[1].Value, "QUALITY");
            foreach (Opt o in opts)
                Same(o.Key + ": more than one value to choose", (o.Values.Length > 1).ToString(), "True");
            foreach (Opt o in opts)
            {
                Same(o.Key + ": a name for every value", o.Names.Length.ToString(), o.Values.Length.ToString());
                Same(o.Key + ": its default is in its list", (Array.IndexOf(o.Values, o.Otherwise) >= 0).ToString(), "True");
                Same(o.Key + ": no name says (default); the list tags it", string.Join("|", o.Names).Contains("default").ToString(), "False");
                foreach (string[] per in new string[][] { o.Sets, o.Notes, o.Tags, o.NamesFor == null ? null : o.NamesFor(new Store()) })
                    if (per != null) Same(o.Key + ": one for every value", per.Length.ToString(), o.Values.Length.ToString());
                if (o.Ini == null && o.Inis == null && o.Env == null)
                    Same(o.Key + ": used by the launcher itself", (Array.IndexOf(new string[] { "window", "display", "console", "priority", "precompile", "intro", "rr", "mnk", "minimize", "update_check" }, o.Key) >= 0).ToString(), "True");
                if (o.Env != null && !all.Contains("\"" + o.Env + "\""))
                {
                    string on = Array.Find(branches, b => Git(repo, "grep -l -w " + o.Env + " " + b + " -- crates apps").Length > 0);
                    Same(o.Key + ": larp reads " + o.Env, (on != null).ToString(), "True");
                    Console.WriteLine("note " + o.Key + ": " + o.Env + " is read on " + on + ", not in this tree yet");
                }
                if (o.Inis != null)
                {
                    Same(o.Key + ": texts for every value", o.Presets.Length.ToString(), o.Values.Length.ToString());
                    for (int k = 0; k < o.Inis.Length; k++)
                    {
                        // A title's field (untested) or one whose default is the console's (console_field): its list.
                        Match m = Regex.Match(settings[0], "(?:untested|console_field)\\(\"" + o.Inis[k] + "\",[^\n]*?Kind::\\w+, (\\w+), When");
                        string list = Regex.Match(settings[0], "const " + m.Groups[1].Value + ": &\\[Choice\\] = &\\[(.*?)\\];").Groups[1].Value;
                        Same(o.Key + ": settings.ini has " + o.Inis[k], (m.Success && list.Length > 0).ToString(), "True");
                        for (int n = 0; n < o.Presets.Length; n++)
                        {
                            string[] texts = o.Presets[n];
                            if (texts != null) Same(o.Key + " " + o.Values[n] + ": " + o.Inis[k] + " takes " + texts[k], (texts[k] == "default" || list.Contains("c(\"" + texts[k] + "\"")).ToString(), "True");
                        }
                    }
                }
                if (o.Ini == null) continue;
                List<string> takes = new List<string>(new string[] { "default" });
                for (int n = 0; n < settings.Count; n++)
                {
                    Match m = Regex.Match(settings[n], "key: \"" + o.Ini + "\",.*?choices: (SWITCH|&\\[(.*?)\\]|[A-Z_]+),\\s*when:", RegexOptions.Singleline);
                    if (!m.Success) continue;
                    // A list of its own name (MOUSE_SENS): its const's.
                    string named = m.Groups[1].Value != "SWITCH" && !m.Groups[1].Value.StartsWith("&")
                        ? Regex.Match(settings[n], "const " + m.Groups[1].Value + ": &\\[Choice\\] =\\s*&\\[(.*?)\\];", RegexOptions.Singleline).Groups[1].Value : null;
                    if (takes.Count == 1 && n > 0) Console.WriteLine("note " + o.Key + ": settings.ini has " + o.Ini + " on " + branches[n - 1] + ", not in this tree yet");
                    if (m.Groups[1].Value == "SWITCH") takes.AddRange(new string[] { "off", "on" });
                    foreach (Match c in Regex.Matches(named ?? m.Groups[2].Value, "c\\(\"([^\"]*)\"")) takes.Add(c.Groups[1].Value);
                }
                Same(o.Key + ": settings.ini has " + o.Ini, (takes.Count > 1).ToString(), "True");
                // A row that Takes its own values (resolution's sizes) and its Custom need no entry.
                foreach (string v in o.Values)
                    if (o.Takes == null || !(o.Takes(v) || v == "custom")) Same(o.Key + ": " + o.Ini + " takes " + v, takes.Contains(v).ToString(), "True");
                // And the other way (the rework): the row has every value this tree's settings.ini (F10) takes for its key,
                // so a value picked in F10 shows here and Play never writes another over it. `default` is the row's own
                // default (Pull); the upscaler's dlss-rr is the Ray Reconstruction row's (Pull and Push); a row that
                // Takes values (resolution) has its own check below.
                Match own = Regex.Match(settings[0], "key: \"" + o.Ini + "\",(?:(?!\\bkey: \").)*?choices: (SWITCH|&\\[(.*?)\\]|[A-Z_]+),\\s*(?://[^\n]*\\s*)*when:", RegexOptions.Singleline);
                if (own.Success && o.Takes == null)
                {
                    List<string> game = new List<string>();
                    if (own.Groups[1].Value == "SWITCH") game.AddRange(new string[] { "off", "on" });
                    string ownNamed = own.Groups[1].Value != "SWITCH" && !own.Groups[1].Value.StartsWith("&")
                        ? Regex.Match(settings[0], "const " + own.Groups[1].Value + ": &\\[Choice\\] =\\s*&\\[(.*?)\\];", RegexOptions.Singleline).Groups[1].Value : null;
                    foreach (Match c in Regex.Matches(ownNamed ?? own.Groups[2].Value, "c\\(\"([^\"]*)\"")) game.Add(c.Groups[1].Value);
                    Same(o.Key + ": F10's values of " + o.Ini + " were read", (game.Count > 1).ToString(), "True");
                    foreach (string v in game)
                        if (!(o.Ini == "upscaler" && v == "dlss-rr")) Same(o.Key + ": the row has F10's " + o.Ini + " = " + v, o.Has(v).ToString(), "True");
                }
            }
            Same("--console takes series-x and series-s", all.Contains("SeriesX,").ToString() + all.Contains("SeriesS,").ToString(), "TrueTrue");
            // The sizes: auto, Custom, or a size larp takes as it is (resolution.rs fit); larp's own list is such.
            foreach (string v in Array.Find(opts, o => o.Key == "resolution").Values)
                Same("resolution: larp takes " + v, (v == "auto" || v == "custom" || Settings.FitSize(v) == v).ToString(), "True");
            foreach (Match c in Regex.Matches(Regex.Match(settings[0], "key: \"resolution\",.*?when:", RegexOptions.Singleline).Value, @"c\(""(\d+x\d+)"""))
                Same("resolution: larp's " + c.Groups[1].Value + " is a size as it is", Settings.FitSize(c.Groups[1].Value), c.Groups[1].Value);
        }

        static string Touch(string file, string text, int daysAgo)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(file));
            File.WriteAllText(file, text);
            File.SetLastWriteTimeUtc(file, DateTime.UtcNow.AddDays(-daysAgo));
            return file;
        }

        // The Controls page's mode (1.3.2, owner: "a simple keyboard and mouse or controller button to select mode then
        // the options for each"): Keyboard & Mouse (1.3.1's default, LARP_CONTROLS unset) or Controller (LARP_CONTROLS=pad).
        static void ControlModeTests(Opt[] opts)
        {
            Opt mode = Array.Find(opts, o => o.Key == "controls");
            Same("mode: the Controls page's first row, two choices", Settings.In(opts, Group.Controls)[0].Key + " " + string.Join("|", mode.Names) + " " + mode.Kind, "controls Keyboard & Mouse|Controller Segments");
            Same("mode: Keyboard & Mouse by default, as 1.3.1 (no LARP_CONTROLS)", Settings.Value(new Store(), opts, "controls") + " " + Env(new Store(), opts).Contains("LARP_CONTROLS"), "kbm False");
            Same("mode: a stored value no list has is Keyboard & Mouse", Settings.Value(Stored("controls", "keyboard+pad"), opts, "controls") + " " + Settings.PadOnly(Stored("controls", "keyboard+pad")), "kbm False");
            // Controller: LARP_CONTROLS=pad, and none of the keyboard and mouse rows' variables.
            Same("mode: Controller", Env(Stored("controls", Settings.PadMode, "mouse_confine", "off", "vehicle_auto_center", "off"), opts),
                "LARP_CONTROLS=pad LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("mode: Keyboard & Mouse keeps the mouse rows", Env(Stored("controls", "kbm", "mouse_confine", "off"), opts).Contains("LARP_MOUSE_CONFINE=0") + " " + Env(Stored("controls", "kbm"), opts).Contains("LARP_CONTROLS"), "True False");
            // The prompts row stays in both. It is settings.ini's button_prompts, as F10's (the rework: no variable, which fixed
            // F10's row for the run); Automatic is larp's own (it follows the device; with Controller the pad's pictures).
            Opt prompts = Array.Find(opts, o => o.Key == "prompts");
            Same("mode: the prompts are the row's, in settings.ini", prompts.Ini + " " + (prompts.Env == null) + " " + Env(Stored("controls", Settings.PadMode, "prompts", "playstation"), opts).Contains("LARP_PROMPTS"), "button_prompts True False");
            // Further switches still override it (testers).
            Same("mode: Further switches win", Env(Stored("controls", Settings.PadMode, "extra", "CONTROLS=mnk"), opts).Contains("LARP_CONTROLS=mnk") + " " + Env(Stored("extra", "LARP_CONTROLS=pad"), opts).Contains("LARP_CONTROLS=pad"), "True True");
            // What each mode shows: the keyboard and mouse section with Keyboard & Mouse, a controller's rows with Controller.
            Store kbm = Stored("controls", "kbm"), pad = Stored("controls", Settings.PadMode);
            Func<Store, Group, string> rows = (st, g) => string.Join(",", Array.ConvertAll(Array.FindAll(Settings.In(opts, g), o => Settings.ShownIn(o, st)), o => o.Key));
            Same("mode: Keyboard & Mouse's Controls rows", rows(kbm, Group.Controls), "controls,prompts");
            Same("mode: Controller's Controls rows", rows(pad, Group.Controls), "controls,prompts,pad_rumble,pad_first_person_hold,ds_triggers,ds_trigger_strength,ds_haptics,ds_lightbar");
            Same("mode: the keyboard and mouse rows", rows(kbm, Group.Keyboard) + " / " + rows(pad, Group.Keyboard), "mnk,mouse_sens,aim_sens,mouse_confine,vehicle_auto_center / ");
            Same("mode: the other pages show every row", (rows(pad, Group.Display) == rows(kbm, Group.Display) && rows(kbm, Group.Display).Length > 0).ToString(), "True");
            // As the page lays them out: the panels as tall as the rows each mode shows.
            Func<Store, Group, int> high = (st, g) => new OptionsPanel(st, new HelpPane(), 500, Settings.In(opts, g), delegate { }).Height;
            Same("mode: laid out", high(kbm, Group.Controls) + " " + high(pad, Group.Controls) + " " + (high(kbm, Group.Keyboard) > 0) + " " + high(pad, Group.Keyboard),
                OptionsPanel.HeightFor(2) + " " + OptionsPanel.HeightFor(8) + " True 0");
            // A new install's first start: Controller when a controller is connected, else Keyboard & Mouse.
            Same("mode: a new install's", Settings.FirstMode(0) + " " + Settings.FirstMode(1) + " " + Settings.FirstMode(2), "kbm pad pad");
        }

        // Bringing things over from an older larp-dilih folder beside this one (CarryOver), in temporary folders.
        static void CarryOverTests(Opt[] opts)
        {
            string top = Path.Combine(Path.GetTempPath(), "larp-launcher-test-carry-" + Guid.NewGuid().ToString("N"));
            string here = Path.Combine(top, "larp-dilih-new"), a = Path.Combine(top, "larp-dilih-a"), b = Path.Combine(top, "larp-dilih-b"), game = Path.Combine(top, "game");
            try
            {
                Touch(Path.Combine(here, @"bin\larp.exe"), "", 0);
                Touch(Path.Combine(here, CarryOver.Keys), "# Scheme = default\r\nA = Space\r\nINPUT_RELOAD = R\r\n", 0);
                Touch(Path.Combine(a, "larp-launcher.exe"), "", 5);
                Directory.CreateDirectory(Path.Combine(a, "data"));
                Touch(Path.Combine(b, @"bin\larp.exe"), "", 9);
                Touch(Path.Combine(b, @"data\7952987A\saves\0009000000000001\slot"), "save", 9);
                Touch(Path.Combine(b, @"data\7952987A\settings.ini"), "[picture]\nupscaler = fsr\nframe_rate = 40\ngone_option = 1\n", 9);
                Touch(Path.Combine(b, @"cache\pipelines.bin"), "shaders", 9);
                Touch(Path.Combine(b, CarryOver.Keys), "# Scheme = default\nA = Space\nINPUT_RELOAD = R\n", 9);
                // A game folder that also has a launcher and data\ (and is the newest): never a source.
                Touch(Path.Combine(game, "larp-launcher.exe"), "", 0);
                Touch(Path.Combine(game, "shaders.rpf"), "", 0);
                Directory.CreateDirectory(Path.Combine(game, "data"));
                Directory.CreateDirectory(Path.Combine(top, @"no-data\bin"));
                Touch(Path.Combine(top, @"no-data\larp-launcher.exe"), "", 0);

                Same("carry: newest older folder", Path.GetFileName(CarryOver.Newest(here, false)), "larp-dilih-a");

                // A release unpacked into a folder of its own: Larp-dilih-1.2.4.1\larp-dilih-old beside Larp-dilih-1.3\larp-dilih-new2
                // (players: the bring-over found nothing, and picking the outer folder was refused).
                string nested = Path.Combine(top, "nested"), oldIn = Path.Combine(nested, @"Larp-dilih-1.2.4.1\larp-dilih-old"), newIn = Path.Combine(nested, @"Larp-dilih-1.3\larp-dilih-new2");
                Touch(Path.Combine(oldIn, "larp-launcher.exe"), "", 3);
                Touch(Path.Combine(oldIn, @"data\7952987A\saves\0009000000000001\slot"), "save", 3);
                Touch(Path.Combine(newIn, @"bin\larp.exe"), "", 0);
                Same("carry: nested, found at the first start", Path.GetFileName(CarryOver.Newest(newIn, true) ?? ""), "larp-dilih-old");
                Same("carry: nested, the outer folder picked", Path.GetFileName(CarryOver.Resolve(Path.Combine(nested, "Larp-dilih-1.2.4.1"))), "larp-dilih-old");
                Same("carry: nested, an install picked as it is", CarryOver.Resolve(oldIn) == oldIn ? "same" : "changed", "same");
                Same("carry: nested, the outer folder is not refused once resolved", (CarryOver.Refuse(CarryOver.Resolve(Path.Combine(nested, "Larp-dilih-1.2.4.1")), newIn) ?? "ok"), "ok");
                Same("carry: newest with saves", Path.GetFileName(CarryOver.Newest(here, true)), "larp-dilih-b");
                Same("carry: refused", (CarryOver.Refuse(game, here) ?? "").Contains("game's folder") + " " + (CarryOver.Refuse(here, here) ?? "").Contains("own folder") + " " + (CarryOver.Refuse(here + "\\", here) != null) + " " + (CarryOver.Refuse(top, here) != null) + " " + (CarryOver.Refuse(b, here) == null),
                    "True True True True True");
                Same("carry: backup name", CarryOver.BackupName(@"X:\none\data", new DateTime(2026, 12, 7, 15, 30, 0)), @"X:\none\data.before-carry-over-20261207-1530");
                Directory.CreateDirectory(Path.Combine(here, "data.before-carry-over-20261207-1530"));
                Same("carry: backup name taken", Path.GetFileName(CarryOver.BackupName(Path.Combine(here, "data"), new DateTime(2026, 12, 7, 15, 30, 0))), "data.before-carry-over-20261207-1530-2");
                Directory.Delete(Path.Combine(here, "data.before-carry-over-20261207-1530"));
                Same("carry: move on the same drive only", CarryOver.SameDrive(@"C:\a\x", @"c:\b") + " " + CarryOver.SameDrive(@"C:\a", @"D:\a"), "True False");
                Same("carry: keys differ (line ends no) / text / none here / none there / 1.3's layout never",
                    CarryOver.BindingsDiffer(Path.Combine(b, CarryOver.Keys), Path.Combine(here, CarryOver.Keys)) + " " + CarryOver.BindingsDiffer(Path.Combine(here, CarryOver.Keys), Touch(Path.Combine(top, "mine.ini"), "A = E\nINPUT_RELOAD = R\n", 0))
                    + " " + CarryOver.BindingsDiffer(Path.Combine(b, CarryOver.Keys), Path.Combine(top, "none.ini")) + " " + CarryOver.BindingsDiffer(Path.Combine(top, "none.ini"), Path.Combine(here, CarryOver.Keys))
                    + " " + CarryOver.BindingsDiffer(Touch(Path.Combine(top, "old13.ini"), "Sensitivity = 0.135\nA = Space, Enter\n", 0), Path.Combine(top, "none.ini")), "False True True False False");
                Touch(Path.Combine(b, "BUILD.txt"), "larp-dilih tester package larp-dilih-1a2b3c4\r\nBuilt ...", 9);
                Same("carry: version", CarryOver.Version(b) + " / " + CarryOver.Version(a), "larp-dilih-1a2b3c4 / (version not known)");


                // The first start: asked while there are no saves here; never after "Don't ask again".
                Store s = new Store();
                string source;
                Same("carry: asked at the first start", CarryOver.ShouldAsk(s, here, out source) + " " + Path.GetFileName(source ?? ""), "True larp-dilih-b");
                // A copy cancelled leaves nothing behind; a copy keeps the source and backs up what was here.
                Touch(Path.Combine(here, @"data\7952987A\settings.ini"), "[picture]\nupscaler = dlss\n", 0);
                DateTime now = new DateTime(2026, 12, 7, 15, 30, 0);
                string cancelled = "no";
                try { CarryOver.Carry(Path.Combine(b, "data"), Path.Combine(here, "data"), false, now, n => { }, () => true); }
                catch (OperationCanceledException) { cancelled = "yes"; }
                Same("carry: cancelled copy", cancelled + " " + File.ReadAllText(Path.Combine(here, @"data\7952987A\settings.ini")).Trim() + " " + Directory.Exists(Path.Combine(here, "data.carrying")), "yes [picture]\nupscaler = dlss False");
                long counted = 0;
                string kept = CarryOver.Carry(Path.Combine(b, "data"), Path.Combine(here, "data"), false, now, n => counted += n, () => false);
                Same("carry: data copied, old kept, backup made", Path.GetFileName(kept) + " " + File.Exists(Path.Combine(b, @"data\7952987A\saves\0009000000000001\slot")) + " " + CarryOver.HasSaves(Path.Combine(here, "data")) + " " + (counted == CarryOver.Size(Path.Combine(b, "data"))),
                    "data.before-carry-over-20261207-1530 True True True");
                // The data folder is this install's own (owner 12-12): with the saves carried in, no question.
                Same("carry: no question once this install has saves", CarryOver.ShouldAsk(new Store(), here, out source).ToString(), "False");
                Same("carry: cache moved", CarryOver.Carry(Path.Combine(b, "cache"), Path.Combine(here, "cache"), true, now, n => { }, () => false) + " " + Directory.Exists(Path.Combine(b, "cache")) + " " + File.Exists(Path.Combine(here, @"cache\pipelines.bin")), " False True");
                // The rows from the carried settings.ini: its values in, a key this version lacks ignored, a row it lacks at its default.
                Store rows = Stored("synced", "1");
                Settings.Pull(rows, opts, Path.Combine(here, @"data\7952987A\settings.ini"));
                Same("carry: settings reloaded", Settings.Value(rows, opts, "upscaler") + " " + Settings.Value(rows, opts, "fps") + " " + Settings.Value(rows, opts, "hud_scale") + " " + rows.Has("gone_option"), "fsr 40 100% False");
                // A data folder set inside the old folder points here after it is carried.
                Store folders = Stored("data_dir", Path.Combine(b, "data"), "cache_dir", @"Z:\elsewhere\cache");
                CarryOver.Unpoint(folders, b);
                Same("carry: a folder inside the old one back to the default", folders.Get("data_dir", "") + "|" + folders.Get("cache_dir", ""), @"|Z:\elsewhere\cache");

                Directory.Delete(Path.Combine(here, "data"), true);
                CarryOver.NeverAsk(Store.Load());
                Same("carry: don't ask again kept", Store.Load().Get(CarryOver.AskKey, "") + " " + CarryOver.ShouldAsk(Store.Load(), here, out source), "never False");
            }
            finally { try { Directory.Delete(top, true); } catch (IOException) { } try { Directory.Delete(Store.Dir, true); } catch (IOException) { } }
        }

        // Mouse and keyboard (1.4, larp-frontier's): the built-in layouts, the rows the editor shows and writes, the key
        // names bindings.ini knows, the bindings.ini a run is given and the variables Play sets.
        static void KeyBindingsTests(Opt[] opts, string repo)
        {
            string dir = Path.Combine(repo, @"crates\larp-hle\src\modules\gameinput");
            string def = KeyBindings.Default(false), classic = KeyBindings.Default(true);
            Same("bindings: the default layout is built in, as the repository has it", (def.Replace("\r\n", "\n") == File.ReadAllText(Path.Combine(dir, "bindings.txt")).Replace("\r\n", "\n")).ToString(), "True");
            Same("bindings: the Classic layout too", (classic.Replace("\r\n", "\n") == File.ReadAllText(Path.Combine(dir, "bindings-classic.txt")).Replace("\r\n", "\n")).ToString(), "True");
            Same("bindings: the schemes", KeyBindings.Classic(def) + " " + KeyBindings.Classic(classic), "False True");
            List<string[]> rows = KeyBindings.Rows(def);
            Func<List<string[]>, string, string> keys = (list, name) => { string[] r = list.Find(x => x[0] == name); return r == null ? "(none)" : r[1]; };
            Same("bindings: frontier's defaults", keys(rows, "A") + " / " + keys(rows, "Y") + " / " + keys(rows, "RT") + " / " + keys(rows, "INPUT_RELOAD"), "Space, Enter / E / Mouse1 / R");
            Same("bindings: the settings are no rows", keys(rows, "Sensitivity") + " " + keys(rows, "MenuMouse") + " " + rows.Exists(r => r[0].StartsWith("Alias")), "(none) (none) False");
            Same("bindings: an axis row", keys(rows, "Axis INPUT_VEH_FLY_PITCH_UD"), "Num5, Num8");
            Same("bindings: labels", KeyBindings.Label("Y", false) + " | " + KeyBindings.Label("A", true) + " | " + KeyBindings.Label("INPUT_VEH_CAR_ATTACK", false),
                "Y / Triangle: interact, enter (car: exit) | A / Cross: run, sprint (car: handbrake) | Vehicle: Car attack");
            string one = KeyBindings.SetRow("# c\r\nA = Space, Enter # jump\r\nINPUT_SELECT_NEXT_WEAPON = WheelDown @ INPUT_JUMP\r\n", "A", "G");
            one = KeyBindings.SetRow(one, "INPUT_SELECT_NEXT_WEAPON", "Num3");
            one = KeyBindings.SetRow(one, "LookUp", "I");
            Same("bindings: a row written in place, its comment and context kept, a new one added",
                one, "# c\r\nA = G # jump\r\nINPUT_SELECT_NEXT_WEAPON = Num3 @ INPUT_JUMP\r\nLookUp = I\r\n");
            Same("bindings: key names", KeyBindings.KeyName(0x41) + " " + KeyBindings.KeyName(0x20) + " " + KeyBindings.KeyName(0xA2) + " " + KeyBindings.KeyName(0x65) + " " + KeyBindings.KeyName(0x7B) + " " + KeyBindings.KeyName(0xBC),
                "A Space Ctrl Num5 F12 0xBC");
            Same("bindings: mouse names", KeyBindings.ButtonName(System.Windows.Forms.MouseButtons.Left) + " " + KeyBindings.ButtonName(System.Windows.Forms.MouseButtons.XButton2), "Mouse1 Mouse5");
            Same("bindings: recorded", KeyBindings.Recorded("Space, Enter", "G", false) + " / " + KeyBindings.Recorded("Space, Enter", "G", true) + " / " + KeyBindings.Recorded("Space", "space", true), "G / Space, Enter, G / Space");

            string root = Path.Combine(Path.GetTempPath(), "larp-bindings-test-" + Guid.NewGuid().ToString("N"));
            string larp = Path.Combine(root, @"bin\larp.exe"), shipped = Path.Combine(root, @"bin\bindings.ini"), mine = Path.Combine(root, "mine.ini");
            Func<Store, string> given = s => { string v; return Settings.Environment_(s, opts, larp).TryGetValue("LARP_MNK_BINDINGS", out v) ? v : "(none)"; };
            try
            {
                Touch(larp, "", 0);
                Same("bindings: none beside larp.exe, none given", given(new Store()), "(none)");
                Same("bindings: made from the default the first time", KeyBindings.Ensure(shipped) + " " + KeyBindings.Ensure(shipped) + " " + (File.ReadAllText(shipped).Replace("\r\n", "\n") == def.Replace("\r\n", "\n")), "True False True");
                Dictionary<string, string> env = Settings.Environment_(new Store(), opts, larp);
                string v;
                Same("bindings: Play turns native mouse and keyboard on by default, the menus' hover pointer not (1.4.1)",
                    env["LARP_MNK"] + " " + env["LARP_NATIVE_INPUT"] + " " + (env["LARP_MNK_BINDINGS"] == shipped) + " " + (env["LARP_NATIVE_BINDINGS"] == shipped) + " " + env.ContainsKey("LARP_MENU_POINTER") + " " + env.ContainsKey("LARP_MAP_MOUSE"),
                    "1 1 True True False False");
                Same("bindings: the hover pointer is a Further switch to opt in",
                    Settings.Environment_(Stored("extra", "LARP_MENU_POINTER=hover"), opts, larp)["LARP_MENU_POINTER"], "hover");
                Same("bindings: off gives none", Settings.Environment_(Stored("mnk", "off"), opts, larp).TryGetValue("LARP_NATIVE_INPUT", out v).ToString() + " " + given(Stored("mnk", "off")), "False (none)");
                Same("bindings: mouse kept in the window unless off", Settings.Environment_(Stored("mouse_confine", "off"), opts, larp)["LARP_MOUSE_CONFINE"] + " " + env.ContainsKey("LARP_MOUSE_CONFINE"), "0 False");
                Touch(mine, "MenuMouse = off\r\nA = Space\r\n", 0);
                Same("bindings: a picked file wins, its MenuMouse = off read", given(Stored("bindings", mine)) + " " + Settings.Environment_(Stored("bindings", mine), opts, larp)["LARP_MAP_MOUSE"], mine + " 0");
                Same("bindings: Controller gives no bindings.ini and no native mouse and keyboard (the keyboard stays out)",
                    given(Stored("bindings", mine, "controls", Settings.PadMode)) + " " + given(Stored("controls", Settings.PadMode)) + " " + Settings.Environment_(Stored("controls", Settings.PadMode), opts, larp).ContainsKey("LARP_MNK") + " " + Settings.Environment_(Stored("controls", Settings.PadMode), opts, larp).ContainsKey("LARP_NATIVE_INPUT") + " " + Settings.Environment_(Stored("controls", Settings.PadMode), opts, larp)["LARP_CONTROLS"],
                    "(none) (none) False False pad");
                Same("bindings: a picked file's row", Settings.BindingsShown(Stored("bindings", mine), opts, larp), mine);
                Same("bindings: an older launcher's choices give the default", given(Stored("bindings", "controls.ini")) + " | " + given(Stored("bindings", "simple")) + " | " + given(Stored("bindings", Path.Combine(root, "gone.ini"))), shipped + " | " + shipped + " | " + shipped);
                Same("bindings: the default's row", Settings.BindingsShown(new Store(), opts, larp), "(default: bindings.ini beside larp.exe) " + shipped);
                string oldKeys = Path.Combine(root, "old-controls.ini");
                Touch(oldKeys, "preset = 6\r\n\r\n[mouse]\r\nsensitivity = 1\r\n", 0);
                Same("bindings: an older version's key file is not given to a run, the default is (#414)",
                    given(Stored("bindings", oldKeys)) + " | " + Settings.OldKeyLayout(oldKeys) + " " + Settings.OldKeyLayout(mine) + " " + Settings.OldKeyLayout(shipped) + " " + Settings.OldKeyLayout(Path.Combine(root, "gone.ini")),
                    shipped + " | True False False False");
                // Play and the Settings page tell the player (#414): only for a picked file of the older layout that is there.
                Same("bindings: an older version's key file is said, others are not (#414)",
                    Settings.OldBindingsPicked(Stored("bindings", oldKeys)) + " | " + (Settings.OldBindingsPicked(Stored("bindings", mine)) == null) + " " + (Settings.OldBindingsPicked(new Store()) == null)
                    + " " + (Settings.OldBindingsPicked(Stored("bindings", "controls.ini")) == null) + " " + (Settings.OldBindingsPicked(Stored("bindings", Path.Combine(root, "gone.ini"))) == null),
                    oldKeys + " | True True True True");
                string sectionOnly = Path.Combine(root, "sections.ini");
                Touch(sectionOnly, "; 1.2\r\n  [keys]  \r\njump = SPACE\r\n", 0);
                Same("bindings: a [section] line alone marks the older layout, as larp's parser has it (#414)",
                    Settings.OldKeyLayout(sectionOnly) + " " + (Settings.OldBindingsPicked(Stored("bindings", sectionOnly)) == sectionOnly), "True True");
                Same("display: borderless is told to the game itself; Windowed is not; Further switches win (#415)",
                    env["LARP_DISPLAY_MODE"] + " " + Settings.Environment_(Stored("window", "window"), opts, larp).ContainsKey("LARP_DISPLAY_MODE") + " " + Settings.Environment_(Stored("extra", "DISPLAY_MODE=windowed"), opts, larp)["LARP_DISPLAY_MODE"],
                    "borderless False windowed");
                // The game makes itself borderless (the launcher posts no Alt+Enter since #415, so this env line is the
                // only request): the player's LARP_DISPLAY_MODE in Further switches wins either way, with or without LARP_.
                Store windowedButTheirs = Stored("window", "window", "extra", "LARP_DISPLAY_MODE=borderless");
                Store borderlessButTheirs = Stored("extra", "display_mode=windowed");
                Same("display: the player's LARP_DISPLAY_MODE wins over the Display mode row (#415)",
                    Settings.Environment_(windowedButTheirs, opts, larp)["LARP_DISPLAY_MODE"] + " " + Settings.Environment_(borderlessButTheirs, opts, larp)["LARP_DISPLAY_MODE"],
                    "borderless windowed");
                Same("bindings: the Classic layout put in, the file kept", KeyBindings.Reset(shipped, true) + " " + KeyBindings.Classic(File.ReadAllText(shipped)) + " " + File.Exists(shipped + ".bak") + " " + KeyBindings.Reset(shipped, true), "True True True False");
            }
            finally { Directory.Delete(root, true); }
        }

        // Save a bug report: which files go in, the user name scrubbed, a file over the limit left out (and said).
        static void BugReportFiles()
        {
            string root = Path.Combine(Path.GetTempPath(), "larp-bugreport-test-" + Guid.NewGuid().ToString("N")), logs = Path.Combine(root, "logs");
            Directory.CreateDirectory(logs);
            try
            {
                DateTime now = new DateTime(2026, 12, 8, 12, 0, 0);
                Action<string, string, double> file = (name, text, hoursAgo) => { File.WriteAllText(Path.Combine(root, name), text); File.SetLastWriteTime(Path.Combine(root, name), now.AddHours(-hoursAgo)); };
                file(@"logs\larp-1.log", "old", 50);
                file(@"logs\larp-2.log", "yesterday", 20);
                file(@"logs\larp-3.log", @"save at C:\Users\Bob\AppData and c:/users/bob/x, not C:\Users\Bobby", 1);
                file(@"logs\precompile.log", "not a run", 0);
                file("settings.ini", "fps = 60", 0);
                file("launcher.ini", "game_exe=D:\\Profiles\\bob\\game.exe", 0);
                Func<DateTime, string> names = at => string.Join(" ", BugReport.Files(logs, at, Path.Combine(root, "settings.ini"), null, Path.Combine(root, "missing.ini"), Path.Combine(root, "launcher.ini"))
                    .ConvertAll(f => f.Key).ToArray());
                Same("bug report: files", names(now), "larp-3.log larp-2.log settings.ini launcher.ini");
                Same("bug report: the previous log only from the last 24 h", names(now.AddHours(10)), "larp-3.log settings.ini launcher.ini");
                Same("bug report: scrub", BugReport.Scrub(File.ReadAllText(Path.Combine(logs, "larp-3.log")), "bob", @"C:\Users\Bob"), @"save at C:\Users\<user>\AppData and c:/users/<user>/x, not C:\Users\Bobby");
                Same("bug report: scrub a profile elsewhere", BugReport.Scrub(@"D:\Profiles\bob\game.exe D:\\Profiles\\bob\\x", "bob", @"D:\Profiles\bob"), @"D:\Profiles\<user>\game.exe D:\\Profiles\\<user>\\x");
                // precompile.log and the game's log, line by line as the launcher writes them (issue #309).
                // A renamed account: the profile folder keeps the old name, taken out too (1.4 review).
                Same("bug report: scrub a renamed account's folder", BugReport.Scrub(@"C:\Users\oldname\x and c:/users/oldname/y and C:\Users\bob\z", "bob", @"C:\Users\oldname"), @"C:\Users\<user>\x and c:/users/<user>/y and C:\Users\<user>\z");
                Same("bug report: log lines of a renamed account", BugReport.LineScrub("bob", @"C:\Users\oldname")(@"C:\Users\oldname\larp"), @"C:\Users\<user>\larp");
                Same("bug report: no save notes", BugReport.NoNotes("[launcher]\r\nheap=set\r\nsave_note.main.Player=my words\r\nui=dark\r\n"), "[launcher]\r\nheap=set\r\nui=dark\r\n");
                Func<string, string> scrubLine = BugReport.LineScrub("bob", @"C:\Users\Bob");
                Same("log lines: precompile's folder", scrubLine(@"precompile: blobs into C:\Users\Bob\AppData\Local\larp\cache\pipelines\0a1b"), @"precompile: blobs into C:\Users\<user>\AppData\Local\larp\cache\pipelines\0a1b");
                Same("log lines: the switches' line", scrubLine(@"# launcher 1.3.3; LARP_CACHE_DIR=C:\Users\bob\AppData\Local\larp\cache LARP_LOG_DIR=c:/users/BOB/logs"), @"# launcher 1.3.3; LARP_CACHE_DIR=C:\Users\<user>\AppData\Local\larp\cache LARP_LOG_DIR=c:/users/<user>/logs");
                Same("log lines: a line without the name as it was", scrubLine("precompile: up to date (nothing changed since the last precompile)"), "precompile: up to date (nothing changed since the last precompile)");
                Same("log lines: a longer name kept", scrubLine(@"C:\Users\Bobby\x and bob alone"), @"C:\Users\Bobby\x and bob alone");
                Same("log lines: a profile elsewhere", BugReport.LineScrub("bob", @"D:\Profiles\bob")(@"D:\Profiles\bob\larp\cache"), @"D:\Profiles\<user>\larp\cache");
                Same("log lines: no user name, nothing taken out", BugReport.LineScrub("", null)(@"C:\Users\bob\x"), @"C:\Users\bob\x");
                // 1.5: larp's newest crash dump of the last 24 h goes too, the user name in its paths overwritten in place.
                file(@"logs\larp-crash-20261206-010101-7.dmp", "old dump", 60);
                file(@"logs\larp-crash-20261208-110000-9.dmp", "new dump", 1);
                Same("bug report: the newest dump of the last 24 h", Path.GetFileName(BugReport.NewestDump(logs, now)) + " " + (BugReport.NewestDump(logs, now.AddHours(30)) == null), "larp-crash-20261208-110000-9.dmp True");
                byte[] wide = Encoding.Unicode.GetBytes(@"C:\Users\Bob\x.dll C:\Users\Bobby\y.dll"), narrow = Encoding.ASCII.GetBytes(@"c:/users/BOB/z bob");
                byte[] dump = new byte[wide.Length + narrow.Length];
                wide.CopyTo(dump, 0);
                narrow.CopyTo(dump, wide.Length);
                BugReport.ScrubBytes(dump, new List<string> { "bob" });
                Same("bug report: a dump's user name overwritten, same length", Encoding.Unicode.GetString(dump, 0, wide.Length) + "|" + Encoding.ASCII.GetString(dump, wide.Length, narrow.Length), @"C:\Users\xxx\x.dll C:\Users\Bobby\y.dll|c:/users/xxx/z bob");
                File.Delete(Path.Combine(logs, "larp-crash-20261206-010101-7.dmp"));
                File.Delete(Path.Combine(logs, "larp-crash-20261208-110000-9.dmp"));
                string sys = BugReport.System_(null, null, false);
                Same("bug report: system.txt has its lines", (sys.Contains("Windows: ") && sys.Contains("Processor: ") && sys.Contains("RAM: ") && sys.Contains("Card: ") && sys.Contains(" Hz")).ToString(), "True");
                Same("bug report: system.txt says Developer mode", sys.Contains("Developer mode: off") + " " + BugReport.System_(null, null, true).Contains("Developer mode: ON (LARP_DEV=1"), "True True");
                // The shader heap's state is in system.txt (the line is there on any card; its words are tested with HeapWord).
                Same("bug report: system.txt says the shader heap", (sys.Contains("NVIDIA shader heap: ") && BugReport.System_(null, null, false, "declined -1").Contains("NVIDIA shader heap: ")).ToString(), "True");
                string zip = Path.Combine(root, "report.zip");
                BugReport.Write(zip, BugReport.Files(logs, now, Path.Combine(root, "settings.ini")), "Windows: test\r\n", 12, "bob", @"C:\Users\Bob");
                using (System.IO.Compression.ZipArchive z = new System.IO.Compression.ZipArchive(File.OpenRead(zip)))
                {
                    List<string> got = new List<string>();
                    foreach (System.IO.Compression.ZipArchiveEntry e in z.Entries) got.Add(e.FullName);
                    Same("bug report: zip entries (larp-3.log over the 12-byte test limit)", string.Join(" ", got.ToArray()), "larp-2.log settings.ini saves-tree.txt system.txt");
                    using (StreamReader r = new StreamReader(z.GetEntry("system.txt").Open()))
                        Same("bug report: the left-out file is said", r.ReadToEnd(), "Windows: test\r\nLeft out: larp-3.log (0 MB, over 0 MB)\r\n");
                }
            }
            finally { Directory.Delete(root, true); }
        }

        // LARP_EXTRA_RESOLUTIONS (PR #349): seven more sizes in the Resolution rows, read from Further switches or the
        // launcher's environment, and given to the game by Play. Without it the list is as before; 5K is in both.
        static void ExtraResolutionPresets()
        {
            const string key = Settings.ExtraResolutionsSwitch;
            string[] none = new string[0];
            List<string> off = Settings.ResolutionSizes(none, false), on = Settings.ResolutionSizes(none, true);
            Same("extra sizes: off is larp's list as before", string.Join(",", off.ToArray()), string.Join(",", Settings.Listed(Settings.StandardSizes).ToArray()));
            Same("extra sizes: off has 5K and none of the seven", off.Contains("5120x2880") + " " + off.Exists(v => Array.IndexOf(Settings.ExtraSizes, v) >= 0), "True False");
            Same("extra sizes: on adds the seven, in pixel order",
                string.Join(",", on.FindAll(v => !off.Contains(v)).ToArray()), "7680x1440,3200x2000,5760x1080,3200x1800,2880x1800,3840x1200,1280x800");
            Same("extra sizes: on keeps 5K and the standard sizes", (on.Contains("5120x2880") && off.TrueForAll(on.Contains)).ToString(), "True");
            Same("extra sizes: each fits as it is", Array.TrueForAll(Settings.ExtraSizes, v => Settings.FitSize(v) == v).ToString(), "True");
            // A display mode that is also an extra (or standard) size is listed once; with the switch off it still shows.
            List<string> displays = Settings.ResolutionSizes(new string[] { "3200x1800", "5120x2880", "7680x1440", "1280x800", "1920x1080" }, true);
            Same("extra sizes: display modes kept once", (displays.Count == on.Count && new HashSet<string>(displays).Count == displays.Count).ToString(), "True");
            Same("extra sizes: a display's own size shows with the switch off", Settings.ResolutionSizes(new string[] { "3200x1800" }, false).Contains("3200x1800").ToString(), "True");
            Same("extra sizes: equal pixels, wider first", (on.IndexOf("7680x1440") + 1 == on.IndexOf("5120x2160")).ToString(), "True");
            // The Resolution row (Play card and Settings > Graphics share it): off and on.
            Opt rowOff = Array.Find(Settings.Options(false), o => o.Key == "resolution"), rowOn = Array.Find(Settings.Options(true), o => o.Key == "resolution");
            Same("extra sizes: the row on has the seven and 5K, each once, auto first, custom last",
                (Array.TrueForAll(Settings.ExtraSizes, v => Array.IndexOf(rowOn.Values, v) >= 0) && Array.IndexOf(rowOn.Values, "5120x2880") >= 0
                 && new HashSet<string>(rowOn.Values).Count == rowOn.Values.Length && rowOn.Values[0] == "auto" && rowOn.Values[rowOn.Values.Length - 1] == "custom").ToString(), "True");
            Same("extra sizes: the row off has 5K, each once", (Array.IndexOf(rowOff.Values, "5120x2880") >= 0 && new HashSet<string>(rowOff.Values).Count == rowOff.Values.Length).ToString(), "True");
            Same("extra sizes: the row on is the row off and the seven", (rowOn.Values.Length - rowOff.Values.Length).ToString(),
                Array.FindAll(Settings.ExtraSizes, v => Array.IndexOf(rowOff.Values, v) < 0).Length.ToString());
            Same("extra sizes: tags", string.Join(",", Array.ConvertAll(new string[] { "3840x1200", "5760x1080", "2880x1800" }, v => rowOn.Tags[Array.IndexOf(rowOn.Values, v)].Split(',')[0])), "32:10,48:9,16:10");
            // The switch: Further switches (either name; =0 there wins over the environment), else the environment.
            Same("extra sizes: switch unset", Settings.ExtraResolutions(new Store(), "").ToString(), "False");
            Same("extra sizes: switch from the environment", Settings.ExtraResolutions(new Store(), "1") + " " + Settings.ExtraResolutions(new Store(), "0"), "True False");
            Same("extra sizes: switch from Further switches", Settings.ExtraResolutions(Stored("extra", "EXTRA_RESOLUTIONS=1"), "") + " " + Settings.ExtraResolutions(Stored("extra", "reflex=boost LARP_EXTRA_RESOLUTIONS=1"), ""), "True True");
            Same("extra sizes: Further switches win, the last item", Settings.ExtraResolutions(Stored("extra", "EXTRA_RESOLUTIONS=0"), "1") + " " + Settings.ExtraResolutions(Stored("extra", "extra_resolutions=0\nLARP_EXTRA_RESOLUTIONS=1"), "0"), "False True");
            // Play: from Further switches as any switch; from the environment carried over (Play drops the others).
            Opt[] opts = Settings.Options();
            Same("extra sizes: Play, not set", Env(new Store(), opts).Contains(key).ToString(), "False");
            Same("extra sizes: Play, from Further switches", Env(Stored("extra", "EXTRA_RESOLUTIONS=1"), opts).Contains(key + "=1").ToString(), "True");
            Environment.SetEnvironmentVariable(key, "1");
            try
            {
                Same("extra sizes: Play, from the environment", Env(new Store(), opts).Contains(key + "=1").ToString(), "True");
                Same("extra sizes: Play, Further switches' 0 wins", Env(Stored("extra", "EXTRA_RESOLUTIONS=0"), opts).Contains(key + "=0").ToString(), "True");
                Same("extra sizes: the environment read when not given", Settings.ExtraResolutions(new Store()).ToString(), "True");
            }
            finally { Environment.SetEnvironmentVariable(key, null); }
            Same("extra sizes: shapes", Settings.Shape("3840x1200") + "," + Settings.Shape("3840x1080") + "," + Settings.Shape("5760x1080") + "," + Settings.Shape("7680x1440") + "," + Settings.Shape("1280x800"), "32:10,32:9,48:9,48:9,16:10");
        }

        // Compare the stock and extended previews on the 16-pixel render grid.
        static void RenderSizeLabels()
        {
            Opt[] opts = Settings.Options(true);
            Opt mode = Array.Find(opts, o => o.Key == "upscaler_mode");
            Store trial = Stored("extra", "LARP_NATIVE_5K=1");
            Same("DLAA preview with default selectors", mode.Of(trial) + " " + mode.NamesFor(trial)[0],
                "performance " + Settings.QualityNames(Settings.Own(), true)[0]);
            Same("stock Auto", mode.NamesFor(new Store())[0], Settings.QualityNames(Settings.Own())[0]);

            // Output, stock DLAA and extended DLAA. A null third field means the stock label is unchanged.
            string[,] sizes = {
                { "7680x4320", "(capped) 50% · 3840x2160", "(capped) 71% · 5440x3056" },
                { "7680x2160", "(capped) 50% · 3840x1088", "100% · 7680x2160" },
                { "5120x2880", "(capped) 75% · 3840x2160", "100% · 5120x2880" },
                { "5120x2160", "(capped) 75% · 3840x1616", "100% · 5120x2160" },
                { "3840x2400", "(capped) 95% · 3648x2288", "100% · 3840x2400" },
                { "3840x2160", "100% · 3840x2160", null },
                { "5120x1440", "(capped) 75% · 3840x1088", "100% · 5120x1440" },
                { "3840x1600", "100% · 3840x1600", null },
                { "3440x1440", "100% · 3440x1440", null },
                { "2560x1600", "100% · 2560x1600", null },
                { "3840x1080", "100% · 3840x1072", null },
                { "2560x1440", "100% · 2560x1440", null },
                { "2560x1080", "100% · 2560x1072", null },
                { "1920x1200", "100% · 1920x1200", null },
                { "1920x1080", "100% · 1920x1072", null },
                { "1664x936",  "100% · 1664x928", null },
                { "1280x720",  "100% · 1280x720", null },
                { "7680x1440", "(capped) 50% · 3840x720", "100% · 7680x1440" },
                { "5760x1080", "(capped) 67% · 3840x720", "100% · 5760x1072" },
                { "3840x1200", "100% · 3840x1200", null },
                { "3200x2000", "100% · 3200x2000", null },
                { "3200x1800", "100% · 3200x1792", null },
                { "2880x1800", "100% · 2880x1792", null },
                { "1280x800",  "100% · 1280x800", null }
            };
            HashSet<string> checkedSizes = new HashSet<string>();
            for (int i = 0; i < sizes.GetLength(0); i++)
            {
                string size = sizes[i, 0];
                checkedSizes.Add(size);
                trial.Set("resolution", size);
                string[] stock = mode.NamesFor(Stored("resolution", size)), extended = mode.NamesFor(trial);
                Same(size + " stock", stock[0], "DLAA " + sizes[i, 1]);
                Same(size + " extended", extended[0], "DLAA " + (sizes[i, 2] ?? sizes[i, 1]));
                for (int n = 1; n < stock.Length; n++) Same(size + " " + mode.Values[n], extended[n], stock[n]);
            }
            Same("checked all standard and extra sizes", checkedSizes.SetEquals(Settings.ResolutionSizes(new string[0], true)).ToString(), "True");

            Same("Balanced rounds with the renderer's scale", Settings.QualityNames("3200x2000")[3], "Balanced 58% · 1856x1152");
            trial.Set("resolution", "16384x2016");
            Same("custom width limit", mode.NamesFor(trial)[0], "DLAA (capped) 50% · 8192x1008");
            trial.Set("resolution", "8192x2048");
            Same("one tile over the limit", mode.NamesFor(trial)[0], "DLAA (capped) 99.5% · 8144x2032");
            trial.Set("resolution", "8200x1440");
            Same("just over the width limit", mode.NamesFor(trial)[0], "DLAA (capped) 99.9% · 8192x1440");
            Same("8K Quality", Settings.QualityNames("7680x4320")[2], "Quality (capped) 50% · 3840x2160");
            Same("8K Performance", Settings.QualityNames("7680x4320")[4], "Performance 50% · 3840x2160");

            trial.Set("resolution", "5120x2880");
            trial.Set("upscaler_mode", "dlaa");
            trial.Set("rr", "on");
            string[] fiveK = mode.NamesFor(trial);
            Same("DLSS with Ray Reconstruction", fiveK[0], "DLAA 100% · 5120x2880");
            Same("5K Ultra quality", fiveK[1], "Ultra quality (capped) 75% · 3840x2160");
            Same("5K Quality", fiveK[2], "Quality 67% · 3408x1920");
            const string capped = "DLAA (capped) 75% · 3840x2160";
            trial.Set("console", "series-s");
            Same("Series S remains capped", mode.NamesFor(trial)[0], capped);
            trial.Set("console", "series-x");
            foreach (string up in new string[] { "fsr", "dittosr", "off" })
            {
                trial.Set("upscaler", up);
                Same(up + " remains capped", mode.NamesFor(trial)[0], capped);
            }
            trial.Set("upscaler", "dlss");
            Coherent.Notes(opts, "AMD Radeon RX 7900 XTX", 24, false);
            Same("DLSS falling back to FSR", mode.NamesFor(trial)[0], capped);
            Coherent.Notes(opts, "NVIDIA GeForce RTX 5090", 32, false);
            Same("DLSS capable again", mode.NamesFor(trial)[0], fiveK[0]);
            trial.Set("extra", "NATIVE_5K=1\nLARP_NATIVE_5K=0");
            Same("last switch wins", mode.NamesFor(trial)[0], capped);
            trial.Set("extra", "NATIVE_5K=off");
            Same("explicit opt-out", mode.NamesFor(trial)[0], capped);
            trial.Set("extra", "NATIVE_5K=1");
            Same("short switch", mode.NamesFor(trial)[0], fiveK[0]);
            Same("Play receives the switch", Env(trial, opts).Contains("LARP_NATIVE_5K=1").ToString(), "True");
        }

        static int Main(string[] args)
        {
            // LARP_EXTRA_RESOLUTIONS from the shell that runs the tests would change the Resolution row and Play's variables.
            Environment.SetEnvironmentVariable(Settings.ExtraResolutionsSwitch, null);
            // The launcher's own settings file (a panel saves it at every pick): in a folder of this run.
            Environment.SetEnvironmentVariable("LARP_LAUNCHER_DIR", Path.Combine(Path.GetTempPath(), "larp-launcher-test-store-" + Guid.NewGuid().ToString("N")));
            // The user folder (saves, settings.ini, cache): one of this run too, never the player's %LOCALAPPDATA%\dilih-stable.
            string userDir = Path.Combine(Path.GetTempPath(), "larp-launcher-test-user-" + Guid.NewGuid().ToString("N"));
            Environment.SetEnvironmentVariable("DILIH_STABLE_HOME", userDir);
            // The render-value warning (RenderMarks) is answered OK here, never a pop-up waiting on a click; the
            // tests of the warning itself set their own answer.
            OptionsPanel.AskRender = delegate (System.Windows.Forms.IWin32Window owner, string text, string title) { return true; };
            // 1.4 (one rule for defaults: the console's): only the monitor's size and the upscaler the card runs, no tier
            // (no Series S, upscaler quality, texture detail or 30 fps by the card or the RAM). The Resolution is Auto,
            // the monitor's own size, whatever its height (owner 12-15).
            Check("NVIDIA GeForce RTX 4060", 8, 15.8, 12, 1080, "resolution=auto upscaler=dlss");
            Check("AMD Radeon RX 6600", 8, 15.8, 6, 1440, "resolution=auto upscaler=fsr");
            Check("NVIDIA GeForce RTX 5080", 15.9, 31.6, 16, 1440, "resolution=auto upscaler=dlss");
            Check("NVIDIA GeForce RTX 4090", 24, 64, 32, 2160, "resolution=auto upscaler=dlss");
            Check("NVIDIA GeForce GTX 1080 Ti", 11, 32, 12, 1440, "resolution=auto upscaler=fsr");
            Check(null, 0, 16, 8, 0, "resolution=auto");

            // Clean old cache: larp.exe's line in the status, the cache's size beside the button.
            Same("cache clean: line", CacheClean.Said("some log\r\ncache: freed 3.10 GB (2 old set(s): ...); 9.00 GB left (cap 24.00 GB)\r\n", 0),
                "Clean old cache: freed 3.10 GB (2 old set(s): ...); 9.00 GB left (cap 24.00 GB)");
            Same("cache clean: no line", CacheClean.Said("error: something\n", 2), "Clean old cache: larp.exe gave no answer (code 2).");
            string cacheDir = Path.Combine(Path.GetTempPath(), "larp-launcher-test-cache-" + Guid.NewGuid().ToString("N"));
            Same("cache size: none", CacheClean.SizeText(cacheDir), "Cache: empty");
            Directory.CreateDirectory(Path.Combine(cacheDir, @"shaders\aaaaaaaaaaaaaaaa\ab"));
            File.WriteAllBytes(Path.Combine(cacheDir, @"shaders\aaaaaaaaaaaaaaaa\ab\cd"), new byte[3 << 20]);
            Same("cache size", CacheClean.SizeText(cacheDir), "Cache: 3 MB");
            Directory.Delete(cacheDir, true);

            // Rows that contradict each other, or need a card this PC lacks: never changed (the rework, owner 12-15; they
            // were put right before Play until then). What the card runs in their place is said; larp.exe falls back.
            Func<string, Store, string> keptRows = (card, st) =>
            {
                string before = st.Get("upscaler", "dlss") + "," + st.Get("rr", "off") + "," + st.Get("framegen", "off") + "," + st.Get("framegen_by", "default");
                Coherent.Says(st, card);
                string after = st.Get("upscaler", "dlss") + "," + st.Get("rr", "off") + "," + st.Get("framegen", "off") + "," + st.Get("framegen_by", "default");
                return before == after ? after : "CHANGED " + before + " -> " + after;
            };
            Same("coherent: AMD, DLSS rows kept", keptRows("AMD Radeon RX 7900 XTX", Stored("upscaler", "dlss", "rr", "on", "framegen", "2x", "framegen_by", "skodar")), "dlss,on,2x,skodar");
            Same("coherent: AMD, the default upscaler kept", keptRows("AMD Radeon RX 6600", Stored()), "dlss,off,off,default");
            Same("coherent: GTX, DLSS generator kept", keptRows("NVIDIA GeForce GTX 1080 Ti", Stored("framegen_by", "dlss")), "dlss,off,off,dlss");
            Same("coherent: Intel keeps MVFG", keptRows("Intel(R) Arc(TM) A770", Stored("upscaler", "fsr", "framegen", "2x", "framegen_by", "mvfg")), "fsr,off,2x,mvfg");
            Same("coherent: RTX keeps them", keptRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "dlss", "rr", "on", "framegen", "3x", "framegen_by", "skodar")), "dlss,on,3x,skodar");
            Same("coherent: no card found, as chosen", keptRows(null, Stored("upscaler", "dlss", "framegen_by", "dlss")), "dlss,off,off,dlss");
            // 1.3: frame generation runs with Upscaler off (the game's own TAA gives it its inputs).
            Same("coherent: upscaler off keeps frame generation and the Ray Reconstruction row", keptRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "off", "framegen", "2x", "rr", "on")), "off,on,2x,default");
            Same("coherent: FSR keeps the Ray Reconstruction row", keptRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "fsr", "rr", "on")), "fsr,on,off,default");
            Same("coherent: what does nothing is said", Coherent.Says(Stored("upscaler", "off", "rr", "on"), "NVIDIA GeForce RTX 5080"), "Ray Reconstruction works only with NVIDIA DLSS: it does nothing with this upscaler.");
            Same("coherent: native TAA with frame generation, nothing said", Coherent.Says(Stored("upscaler", "off", "taa_scale", "1/1", "framegen", "3x"), "NVIDIA GeForce RTX 5080"), "");
            Same("coherent: nothing to say", Coherent.Says(Stored("upscaler", "dlss", "framegen", "2x"), "NVIDIA GeForce RTX 4070"), "");
            // Frame generation (1.4): only the hardware's limits, and those are larp.exe's (it asks NGX and Streamline,
            // and runs Automatic's generator where the one named is not there), with or without the MFG Unlocker.
            Same("coherent: RTX 30, Skodar kept", keptRows("NVIDIA GeForce RTX 3080", Stored("upscaler", "dlss", "rr", "on", "framegen", "3x", "framegen_by", "skodar")), "dlss,on,3x,skodar");
            Same("coherent: RTX 20, DLSS generator kept", keptRows("NVIDIA GeForce RTX 2060", Stored("framegen", "2x", "framegen_by", "dlss")), "dlss,off,2x,dlss");
            Same("coherent: RTX 30, nothing said", Coherent.Says(Stored("framegen", "2x", "framegen_by", "dlss"), "NVIDIA GeForce RTX 3060"), "");
            Same("coherent: GTX 16, DLSS rows kept", keptRows("NVIDIA GeForce GTX 1660 SUPER", Stored("upscaler", "dlss", "rr", "on", "framegen", "2x", "framegen_by", "skodar")), "dlss,on,2x,skodar");
            Same("coherent: GTX, what runs in their place is said", Coherent.Says(Stored("framegen", "2x", "framegen_by", "dlss"), "NVIDIA GeForce GTX 1080 Ti"),
                "DLSS needs an NVIDIA RTX card: on this card AMD FSR upscales in its place. DLSS frame generation needs an NVIDIA RTX card: on this card the Automatic generator's (FSR frame generation) runs in its place.");
            Same("coherent: RTX 40, DLSS generator kept", keptRows("NVIDIA GeForce RTX 4090", Stored("framegen", "2x", "framegen_by", "dlss")), "dlss,off,2x,dlss");
            Same("coherent: RTX 40, 4x kept", keptRows("NVIDIA GeForce RTX 4060 Laptop GPU", Stored("framegen", "4x", "framegen_by", "skodar")), "dlss,off,4x,skodar");
            Same("coherent: RTX 30 + MFG Unlocker, nothing said", Coherent.Says(Stored("framegen", "2x", "framegen_by", "skodar", "mfg_unlocker", "on"), "NVIDIA GeForce RTX 3090"), "");
            Same("coherent: RTX 30 + MFG Unlocker off, kept", keptRows("NVIDIA GeForce RTX 3090", Stored("framegen", "2x", "framegen_by", "skodar", "mfg_unlocker", "off")), "dlss,off,2x,skodar");
            // LARP_FG_UNLOCKER in Further switches (the player's own DLSS frame generation unlocker, third party): the rows
            // stay as chosen, and on RTX 20/30 the Automatic and Skodar notes say Skodar is tried, FSR if Streamline refuses.
            Same("fg unlocker: read from Further switches", Coherent.FgUnlocker(Stored("extra", "FG_UNLOCKER=auto")) + " " + Coherent.FgUnlocker(Stored("extra", "LARP_FG_UNLOCKER=1"))
                + " " + Coherent.FgUnlocker(Stored("extra", "LARP_FG_UNLOCKER=0")) + " " + Coherent.FgUnlocker(Stored()), "True True False False");
            Same("fg unlocker: RTX 30 Skodar kept", keptRows("NVIDIA GeForce RTX 3080", Stored("framegen", "2x", "framegen_by", "skodar", "extra", "LARP_FG_UNLOCKER=auto")), "dlss,off,2x,skodar");
            {
                Func<string, bool, string> fgNotes = (card, on) =>
                {
                    Opt[] o = Settings.Options();
                    Coherent.Notes(o, card, 12, false, on);
                    Opt by = Array.Find(o, x => x.Key == "framegen_by");
                    return by.Notes[Array.IndexOf(by.Values, "default")] + " | " + by.Notes[Array.IndexOf(by.Values, "skodar")];
                };
                Same("fg unlocker: RTX 30 notes", fgNotes("NVIDIA GeForce RTX 3080", true), Coherent.FgUnlockerNote + " | " + Coherent.FgUnlockerNote);
                Same("fg unlocker: RTX 30 without it, FSR", fgNotes("NVIDIA GeForce RTX 3080", false).StartsWith("FSR frame generation").ToString(), "True");
                Same("fg unlocker: RTX 40 notes unchanged", fgNotes("NVIDIA GeForce RTX 4080", true) == fgNotes("NVIDIA GeForce RTX 4080", false) ? "same" : "changed", "same");
            }
            // What a run is given follows the rows as chosen: DLSS on an AMD card is written as DLSS.
            Same("coherent: Push writes the row as chosen", Settings.Value(Stored("upscaler", "dlss"), Settings.Options(), "upscaler"), "dlss");
            foreach (string c in new string[] { "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA GeForce RTX 5090", "NVIDIA RTX 4000 Ada Generation", "NVIDIA RTX PRO 6000 Blackwell Workstation Edition" })
                Same("DLSS frame generation: " + c, Coherent.DlssFg(c).ToString(), "True");
            foreach (string c in new string[] { "NVIDIA GeForce RTX 3090 Ti", "NVIDIA GeForce RTX 2080 Ti", "NVIDIA Quadro RTX 4000", "NVIDIA RTX A4000", "NVIDIA GeForce GTX 1650", "AMD Radeon RX 7900 XTX" })
                Same("no DLSS frame generation: " + c, Coherent.DlssFg(c).ToString(), "False");
            // The card families and what DLSS frame generation makes there, with the MFG Unlocker and without.
            string[][] families = {
                new string[] { "NVIDIA GeForce RTX 5070 Ti", "50", "4", "4" }, new string[] { "NVIDIA RTX PRO 6000 Blackwell Workstation Edition", "50", "4", "4" },
                new string[] { "NVIDIA GeForce RTX 4060 Laptop GPU", "40", "2", "4" }, new string[] { "NVIDIA RTX 5000 Ada Generation", "40", "2", "4" },
                new string[] { "NVIDIA GeForce RTX 3060", "20/30", "0", "2" }, new string[] { "NVIDIA GeForce RTX 2080 Ti", "20/30", "0", "2" },
                new string[] { "NVIDIA RTX A4000", "20/30", "0", "2" }, new string[] { "NVIDIA GeForce GTX 1080 Ti", "", "0", "0" },
                new string[] { "AMD Radeon RX 7900 XTX", "", "0", "0" }, new string[] { "Intel(R) Arc(TM) A770", "", "0", "0" } };
            foreach (string[] f in families)
                Same("family: " + f[0], Coherent.Family(f[0]) + " " + Coherent.DlssMost(f[1], false) + " " + Coherent.DlssMost(f[1], true), f[1] + " " + f[2] + " " + f[3]);
            Same("family: no card found", (Coherent.Family(null) == null) + " " + Coherent.DlssMost(null, false), "True 4");
            Func<string, double, bool, string> notes = (card, gb, unlocker) =>
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, card, gb, unlocker);
                Opt up = Array.Find(o, x => x.Key == "upscaler"), by = Array.Find(o, x => x.Key == "framegen_by");
                return up.Notes[0] + " | " + by.Notes[0] + " | " + by.Notes[1] + " | " + by.Notes[5];
            };
            Func<string, double, bool, string> tags = (card, gb, unlocker) =>
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, card, gb, unlocker);
                Opt fg = Array.Find(o, x => x.Key == "framegen"), mfg = Array.Find(o, x => x.Key == "mfg_unlocker");
                return (fg.Tags == null ? "-" : fg.Tags[2] ?? "-") + " | " + (mfg.Notes[1] ?? "-");
            };
            Same("notes: RTX 30", notes("NVIDIA GeForce RTX 3070", 8, false), "RTX cards. | FSR frame generation with DLSS upscaling (DLSS frame generation needs the MFG Unlocker on this card). | "
                + "Needs the MFG Unlocker on this card (then 2x at most); without it FSR generates. | Streamline checks the card itself and refuses RTX 20/30, with the MFG Unlocker too (#247): FSR frame generation runs instead.");
            Same("notes: RTX 30 + MFG Unlocker", notes("NVIDIA GeForce RTX 3080", 10, true), "RTX cards. | DLSS through the MFG Unlocker, 2x (Streamline refuses Skodar on RTX 20/30; FSR if NVIDIA's driver says no). | "
                + "2x at most on RTX 20/30, through the MFG Unlocker. | Streamline checks the card itself and refuses RTX 20/30, with the MFG Unlocker too (#247): DLSS through the unlocker runs instead.");
            Same("notes: GTX", notes("NVIDIA GeForce GTX 1660 Ti", 6, false), "RTX cards only: this card gets AMD FSR. | FSR frame generation. | RTX cards only: this card gets FSR frame generation. | RTX 40 and 50 cards only: this card gets FSR frame generation.");
            Same("notes: RTX 40", notes("NVIDIA GeForce RTX 4070", 12, false).Split('|')[2].Trim(), "2x on this card; 3x and 4x need the MFG Unlocker (or F10's RTX 40: DLSS 3x and 4x).");
            Same("notes: RTX 40 + MFG Unlocker", notes("NVIDIA GeForce RTX 4070", 12, true).Split('|')[2].Trim(), "Up to 4x with the MFG Unlocker.");
            Same("notes: RTX 50", notes("NVIDIA GeForce RTX 5080", 16, false).Split('|')[2].Trim(), "Up to 4x on this card.");
            Same("notes: no card found, the rows' own", notes(null, 0, false), "RTX cards. | " + Coherent.AutoNote + " | " + Coherent.DlssNote + " | " + Coherent.SkodarNote);
            // 3x and 4x: a tag where only MVFG makes them. A card under 10 GB is not held to 2x (the rework): no tag, a note.
            Same("tags: RTX 50", tags("NVIDIA GeForce RTX 5080", 16, false), "- | Not needed on this card: DLSS makes up to 4x already.");
            Same("tags: RTX 40", tags("NVIDIA GeForce RTX 4070", 12, false), "MVFG | Unlocks DLSS 3x and 4x on this card.");
            Same("tags: RTX 40 + MFG Unlocker", tags("NVIDIA GeForce RTX 4070", 12, true), "- | -");
            Same("tags: RTX 30", tags("NVIDIA GeForce RTX 3080", 10, true), "MVFG | Unlocks DLSS frame generation (2x) on this card.");
            Same("tags: AMD", tags("AMD Radeon RX 7900 XTX", 24, false), "MVFG | Does nothing on this card: DLSS frame generation needs an NVIDIA RTX card.");
            Same("tags: 8 GB RTX 50", tags("NVIDIA GeForce RTX 5060", 7.99, false), "- | Not needed on this card: DLSS makes up to 4x already.");
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, "NVIDIA GeForce RTX 5060", 7.99, false);
                Opt fg = Array.Find(o, x => x.Key == "framegen");
                Same("notes: under 10 GB, 3x and 4x are offered with their note", (fg.Notes[1] ?? "-") + " | " + fg.Notes[2] + " | " + fg.Notes[3] + " | " + fg.Hint.Contains("held"),
                    "- | " + Coherent.SmallCardNote + " | " + Coherent.SmallCardNote + " | False");
                foreach (string v in new string[] { "2x", "3x", "4x" })
                    Same("under 10 GB: frame generation " + v + " runs as chosen", Settings.Value(Stored("framegen", v), o, "framegen"), v);
            }
            Same("tags: no card found", tags(null, 0, false), "- | -");
            // 3x and 4x on RTX 40 through the MFG Unlocker: NVIDIA's own most is 2x there (#351); said again only while it applies.
            {
                Opt[] o = Settings.Options();
                Opt fg = Array.Find(o, x => x.Key == "framegen");
                Func<string> past = () => (fg.Notes[2] ?? "-") + " | " + (fg.Notes[3] ?? "-") + " | " + (fg.Notes[1] ?? "-");
                Coherent.Notes(o, "NVIDIA GeForce RTX 4080", 16, true);
                Same("notes: RTX 40 + MFG Unlocker, 3x and 4x", past(), Coherent.Rtx40PastNote + " | " + Coherent.Rtx40PastNote + " | -");
                Coherent.Notes(o, "NVIDIA GeForce RTX 4080", 16, false);
                Same("notes: RTX 40 without the unlocker", past(), "- | - | -");
                Coherent.Notes(o, "NVIDIA GeForce RTX 5080", 16, true);
                Same("notes: RTX 50 + MFG Unlocker", past(), "- | - | -");
            }
            // The help says this card's line once, before F10's, however often the notes are made again.
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, "NVIDIA GeForce RTX 4070", 12, false);
                Coherent.Notes(o, "NVIDIA GeForce RTX 4070", 12, true);
                string hint = Array.Find(o, x => x.Key == "framegen").Hint;
                Same("help: this card's line once", hint, Settings.FrameGenHint + " This card: DLSS up to 4x with the MFG Unlocker. Also in the game's F10 menu: a change made there shows here.");
            }
            // The generators' names (owner, 1.4: Skodar is Skodar, DLSS is DLSS); the stored values stay as they were.
            {
                Opt by = Array.Find(Settings.Options(), x => x.Key == "framegen_by");
                Same("generators: names", string.Join(",", by.Names), "Automatic,DLSS,AMD FSR,MVFG,Ditto,Skodar");
                Same("generators: values", string.Join(",", by.Values), "default,dlss,fsr,mvfg,ditto,skodar");
            }
            // No frame generation row asks first.
            foreach (Opt o in Settings.Options())
                if (o.Group == Group.FrameGen)
                {
                    foreach (string v in o.Values) Same("frame generation row asks nothing: " + o.Key + " " + v, (RenderMarks.Warning(o, v) == null).ToString(), "True");
                }

            Opt[] opts = Settings.Options();
            Rows(opts, args.Length > 0 ? args[0] : ".");
            // The HDR tone mapper (1.3): right after HDR on the Display page, F10's settings.ini key with F10's values,
            // off by default, no variable of its own (HDR's stays as it was), and in no tier.
            Opt toneMapper = Array.Find(opts, o => o.Key == "hdr_tonemap");
            Same("tone mapper: after HDR on the Display page", (toneMapper != null && toneMapper.Group == Group.Display
                && Array.IndexOf(opts, toneMapper) == Array.FindIndex(opts, o => o.Key == "hdr") + 1).ToString(), "True");
            Same("tone mapper: its key and default", toneMapper.Ini + " " + toneMapper.Otherwise + " " + (toneMapper.Env == null), "hdr_tonemap off True");
            Same("tone mapper: F10's values", string.Join(" ", toneMapper.Values), "off game renodrt aces dice reinhard");
            Same("tone mapper: no variable", Env(Stored("hdr", "on", "hdr_tonemap", "aces"), opts), Env(Stored("hdr", "on"), opts));
            Marks(opts, args.Length > 0 ? args[0] : ".");
            // Every Ray tracing preset writes the sun's and the lamps' shadows Low, or leaves them at default (Auto: the
            // consoles' own, Low): above Low hair casts no shadow in the sun, and lamp shadows draw black 16 x 16 blocks (#244).
            Opt rays0 = Array.Find(opts, o => o.Key == "raytracing");
            Func<string, string> lowOrDefault = v => v == "low" || v == "default" ? "low or default" : v;
            foreach (string[] p in rays0.Presets)
                if (p != null)
                {
                    Same("ray tracing presets: sun shadows low", lowOrDefault(p[Array.IndexOf(rays0.Inis, "rt_directional_shadows")]), "low or default");
                    Same("ray tracing presets: lamp shadows low", lowOrDefault(p[Array.IndexOf(rays0.Inis, "rt_local_shadows")]), "low or default");
                }
            // What Recommended sets is in the rows' lists.
            foreach (KeyValuePair<string, string> p in Recommended.For("NVIDIA GeForce RTX 4060", 8, 15.8, 12, 1080))
                Same("recommended " + p.Key + "=" + p.Value + " is a row's value", (Array.IndexOf(Array.Find(opts, o => o.Key == p.Key).Values, p.Value) >= 0).ToString(), "True");

            // The variables: nothing chosen, every row changed, a stored value no list has (the default runs, as
            // the list shows), Further switches.
            // The F10 menu's About page: the version (three parts) and the log folder.
            Dictionary<string, string> about = Settings.Environment_(new Store(), opts, @"X:\pkg\bin\larp.exe");
            Same("env, F10's About", about["LARP_VERSION"].Split('.').Length + " " + (about["LARP_LOG_DIR"] == Store.LogDir), "3 True");
            Same("env, nothing chosen", Env(new Store(), opts), "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("env, every row changed", Env(Stored("resolution", "1280x720", "vignette", "off", "lumasharpen", "0.65", "vibrance", "-0.3", "sharpen_mode", "cas", "log", "warn", "native_menus", "on", "vise", "off"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_GRAPHICS_MENU=1 LARP_LOG=warn LARP_LUMASHARPEN=0.65 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=cas LARP_VIBRANCE=-0.3 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("env, values no list has", Env(Stored("resolution", "7680x4320", "lumasharpen", "off", "vignette", "menu"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("further switches, several on a line", string.Join("|", Settings.ExtraItems("LARP_MEMORY_LINE=0 LARP_DRIVER_CACHE_PRESSURE_MB=0\nLARP_CACHE_DIR=C:\\My Games\\x\n# c=1\nreflex=boost")),
                "LARP_MEMORY_LINE=0|LARP_DRIVER_CACHE_PRESSURE_MB=0|LARP_CACHE_DIR=C:\\My Games\\x|reflex=boost");
            Same("env, further switches", Env(Stored("extra", "reflex=boost\n# no\nLARP_RESOLUTION = 1920x1080"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_REFLEX=boost LARP_RESOLUTION=1920x1080 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            // The developer override: DEV=1 in Further switches is LARP_DEV=1 (larp.exe's test switches; no setting needs it).
            Same("env, the developer override", Env(Stored("extra", "DEV=1"), opts).Contains("LARP_DEV=1").ToString(), "True");
            // No row is locked, hidden or cut down, with Developer mode or without (the rework; until then a held row or one
            // of a single value was hidden, and a row with some values locked offered a player only the others).
            foreach (Store who in new Store[] { new Store(), Stored("extra", "DEV=1") })
                foreach (Opt o in opts)
                    foreach (string v in o.Values)
                        Same(o.Key + " = " + v + ": a stored value runs as stored" + (Settings.Dev(who) ? " (DEV=1)" : ""), o.Of(Stored("extra", who.Get("extra", ""), o.Key, v)), v);

            // The Developer mode box: kept as DEV=1 in Further switches (one place), so the env follows it.
            Same("dev box: env on / off", Env(Stored("extra", Settings.WithDev("", true)), opts).Contains("LARP_DEV=1") + " " + Env(Stored("extra", Settings.WithDev("DEV=1", false)), opts).Contains("LARP_DEV"), "True False");
            Same("dev box: off by default", Settings.Dev(new Store()) + " " + Env(new Store(), opts).Contains("LARP_DEV"), "False False");
            // Ticking adds one DEV=1; unticking takes out every DEV / LARP_DEV item, also one typed on a line of several;
            // other switches stay. What is typed shows in the box (Settings.Dev reads the same text).
            Same("dev box: on", Settings.WithDev("REFLEX=boost", true).Replace("\n", "|"), "REFLEX=boost|DEV=1");
            Same("dev box: on again keeps one", Settings.WithDev("LARP_DEV=on\nREFLEX=boost", true).Replace("\n", "|"), "REFLEX=boost|DEV=1");
            Same("dev box: off", Settings.WithDev("# mine\nREFLEX=boost dev=yes FOO=1\nLARP_DEV=1\nDEVICE=2\nDEV=1", false).Replace("\n", "|"), "# mine|REFLEX=boost FOO=1|DEVICE=2");
            Same("dev box: typed shows ticked", Settings.Dev(Stored("extra", "dev=yes")) + " " + Settings.Dev(Stored("extra", Settings.WithDev("dev=yes", false))), "True False");
            // The warning: only when turning it on.
            Same("dev box: warns", "" + Settings.DevWarns(false, true) + Settings.DevWarns(true, false) + Settings.DevWarns(true, true) + Settings.DevWarns(false, false), "TrueFalseFalseFalse");
            Same("dev box: the warning", (Settings.DevWarning.Contains("break the picture or crash the game") && Settings.DevWarning.Contains("Every setting can be chosen without it") && Settings.DevWarning.EndsWith("Turn it on?")).ToString(), "True");

            // DEV=1 (or LARP_DEV=1, a switch word that is on) in Further switches.
            Same("dev: the switch words", Settings.Dev(Stored("extra", "DEV=1")) + " " + Settings.Dev(Stored("extra", "LARP_DEV=on")) + " " + Settings.Dev(Stored("extra", "reflex=boost dev=yes"))
                + " " + Settings.Dev(Stored("extra", "DEV=0")) + " " + Settings.Dev(Stored("extra", "DEV=1\nDEV=off")) + " " + Settings.Dev(Stored("extra", "DEVICE=1")) + " " + Settings.Dev(new Store()),
                "True True True False False False False");
            // Ray tracing is not held (console defaults): Auto, the game's own for the console chosen, by default; a
            // player's run offers every preset since 1.4 (1.3.1 to 1.3.3: Auto, Low and Custom alone); F10 marks the
            // values neither console uses.
            Opt rays1 = Array.Find(opts, o => o.Key == "raytracing");
            Same("ray tracing: Auto by default", rays1.Otherwise, "auto");
            Same("ray tracing: the note says Auto is the console's", rays1.Hint.Contains("Auto is the game's own for the console chosen").ToString(), "True");
            foreach (string v in new string[] { "auto", "ultra", "high", "medium", "low", "custom" })
            {
                Same("ray tracing: a player's stored " + v, Settings.Value(Stored("raytracing", v), opts, "raytracing"), v);
                Same("ray tracing: DEV=1 keeps " + v, Settings.Value(Stored("raytracing", v, "extra", "DEV=1"), opts, "raytracing"), v);
            }
            Same("ray tracing: a stored value no list has reads as auto", Settings.Value(Stored("raytracing", "bogus"), opts, "raytracing"), "auto");
            // No row starts greyed out but one Windows itself would refuse (RT position fetch without Windows Developer
            // Mode: shown only where its preview runtime is installed) and the HDR tone mapper, which comes back in a later
            // version (ToneMapper.Later: greyed out unless a research folder of its files is named).
            Same("no row is disabled", string.Join(",", Array.ConvertAll(Array.FindAll(Settings.Options(), o => o.Disabled != null && o.Key != "posfetch" && o.Key != "hdr_tonemap"), o => o.Key)), "");
            Same("the HDR tone mapper: later, unless its files are named", (Array.Find(Settings.Options(), o => o.Key == "hdr_tonemap").Disabled == (ToneMapper.Available() ? null : ToneMapper.Later)).ToString(), "True");
            // "movies" is a row no more (green TV screens): an old saved choice sets nothing.
            Same("env, the other rows changed", Env(Stored("gradient", "off", "overlay", "off", "flare", "off", "dof", "off", "hdr", "on", "mfg_unlocker", "on", "fg_backend", "streamline", "movies", "all", "resolution", "3440x1440", "vignette", "off"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_FG_BACKEND=streamline LARP_HDR=1 LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=1 LARP_NO_DOF=1 LARP_NO_LENS_FLARE=1 LARP_NO_SCREEN_GRADIENT=1 LARP_NO_SCREEN_OVERLAY=1 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            // #203: Screen gradient is a player's row again (held On from 1.3 until the rework): Off runs, with its known issue
            // in the open list's note and the row's help; On is the default and sets nothing.
            Opt gradient = Array.Find(opts, o => o.Key == "gradient");
            Same("screen gradient: off and on", gradient.Of(Stored("gradient", "off")) + " " + string.Join(",", gradient.Names) + " " + (gradient.Disabled == null) + " " + gradient.Otherwise, "off Off,On True on");
            Same("screen gradient: its known issue is a note", gradient.Notes[0] + " | " + gradient.Hint.Contains("Known issue with Off"), "Known issue: blocks in the sky around the sun for some players (#203). | True");
            Same("screen gradient: on sets nothing", Env(Stored("gradient", "on"), opts).Contains("SCREEN_GRADIENT").ToString(), "False");
            Same("env, the mouse rows", Env(Stored("mouse_confine", "off", "vehicle_auto_center", "off"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_MOUSE_CONFINE=0 LARP_SHARPEN_MODE=nis LARP_VEHICLE_AUTO_CENTER=off LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            ControlModeTests(opts);
            // The names of Upscaler quality: the render sizes larp makes (dlss.rs render_size), also of a wide size.
            Same("quality names, 1440p", string.Join("|", Settings.QualityNames("2560x1440")), "DLAA 100% \u00B7 2560x1440|Ultra quality 77% \u00B7 1968x1104|Quality 67% \u00B7 1712x960|Balanced 58% \u00B7 1488x832|Performance 50% \u00B7 1280x720|Ultra performance 33% \u00B7 848x480");
            // #448: past 4K's width the render share is held as larp holds it (dlss.rs most_render_scale).
            Same("quality names, 5K DLAA capped", Settings.QualityNames("5120x2880")[0], "DLAA (capped) 75% \u00B7 3840x2160");
            Same("quality names, 5K quality not capped", Settings.QualityNames("5120x2880")[2], "Quality 67% \u00B7 3408x1920");
            Same("quality names, 8K ultra quality capped", Settings.QualityNames("7680x4320")[1], "Ultra quality (capped) 50% \u00B7 3840x2160");
            Same("most render scale, 4K", Settings.MostRenderScale(3840, 2160).ToString(), "1");
            Same("quality names, 1080p", string.Join("|", Settings.QualityNames("1920x1080")), "DLAA 100% \u00B7 1920x1072|Ultra quality 77% \u00B7 1472x832|Quality 67% \u00B7 1280x720|Balanced 58% \u00B7 1120x624|Performance 50% \u00B7 960x544|Ultra performance 33% \u00B7 640x368");
            // Resolution: any size larp takes (resolution.rs fit) is kept, as larp would make it; others give the default.
            Opt res = Array.Find(opts, o => o.Key == "resolution");
            Same("resolution kept / made / refused", res.Of(Stored("resolution", "7680x4320")) + " " + res.Of(Stored("resolution", "3200x1800")) + " " + res.Of(Stored("resolution", "3441x1441")) + " " + res.Of(Stored("resolution", "banana")),
                "7680x4320 3200x1800 auto auto");
            Same("resolution's default is Auto, the display's own size", res.Otherwise + " " + res.Of(new Store()) + " " + (Settings.Resolved("auto") == Settings.Own()), "auto auto True");
            Same("sizes fitted", string.Join(",", new string[] { Settings.FitSize("3441x1441"), Settings.FitSize("1366x768"), Settings.FitSize("1600x1200"), Settings.FitSize("1280x1024"), Settings.FitSize("1024x768") ?? "null", Settings.FitSize("15360x4320") ?? "null", Settings.FitSize("2560 X 1600") }),
                "3440x1440,1360x768,1600x896,1280x720,null,null,2560x1600");
            Same("sizes listed", string.Join(",", Settings.Listed(new string[] { "1920x1080", "800x600", "2560x1440", "1920x1080", "1366x768", "1360x768", "3840x2160", "3440x1440" }).ToArray()),
                "3840x2160,3440x1440,2560x1440,1920x1080,1360x768");
            Same("resolution's list: auto first, custom last, each once", res.Values[0] + " " + res.Values[res.Values.Length - 1] + " " + (new HashSet<string>(res.Values).Count == res.Values.Length), "auto custom True");
            ExtraResolutionPresets();
            Same("custom's name", res.NamesFor(Stored("resolution", "3200x1800"))[res.Values.Length - 1] + " / " + res.NamesFor(new Store())[res.Values.Length - 1], "Custom: 3200x1800 / Custom size...");
            RenderSizeLabels();
            Same("shapes", Settings.Shape("2560x1440") + "," + Settings.Shape("3440x1440") + "," + Settings.Shape("2560x1080") + "," + Settings.Shape("5120x1440"), ",21:9,21:9,32:9");
            // The rows the F10 menu has are never given as variables (a variable fixes them there).
            Same("env, F10's rows", Env(Stored("upscaler", "fsr", "upscaler_mode", "dlaa", "framegen", "4x", "fps", "30", "textures", "2 levels down", "sharpening", "0.5", "framegen_by", "fsr", "exposure", "+1.0", "first_person", "on", "hud_scale", "150%", "hud_placement", "screen edges"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("arguments", Settings.Arguments(Stored("game_exe", @"D:\g\game.exe", "console", "series-s"), opts), "run \"D:\\g\\game.exe\" --console series-s --execute -- -skipToIIS");
            Same("arguments, the intro played", Settings.Arguments(Stored("game_exe", "g.exe", "intro", "play"), opts), "run \"g.exe\" --console series-x --execute");
            Same("arguments, console not in the list", Settings.Arguments(Stored("game_exe", "g.exe", "console", "xbox"), opts), "run \"g.exe\" --console series-x --execute -- -skipToIIS");

            // Owned add-ons: store ids only (12 letters and digits), upper-cased, each once; given as LARP_OWNED.
            string dropped;
            Same("owned ids", Settings.OwnedIds(" 9pn4llbr8rch, 9PLVSSH8849X;9PN4LLBR8RCH bad-id 9PN4LLBR8RC\n", out dropped) + " | " + dropped,
                "9PN4LLBR8RCH,9PLVSSH8849X | bad-id, 9PN4LLBR8RC");
            Same("owned ids, none", Settings.OwnedIds("", out dropped) + "|" + dropped, "|");
            Same("env, owned add-ons", Env(Stored("owned_addons", "9pn4llbr8rch, nope"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_OWNED=9PN4LLBR8RCH LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("env, owned add-ons, none valid", Env(Stored("owned_addons", "nope"), opts),
                "LARP_DISPLAY_MODE=borderless LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 LARP_VISE=0 VISE_DISABLE_BOOTSTRAP=1");

            // The game folder check: shaders.rpf beside the game's .exe.
            string game = Path.Combine(Path.GetTempPath(), "larp-launcher-test-game-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(game);
            Same("game folder without shaders.rpf", Settings.MissingGameFiles(Path.Combine(game, "game.exe")), "shaders.rpf");
            File.WriteAllText(Path.Combine(game, "shaders.rpf"), "");
            Same("game folder with shaders.rpf", Settings.MissingGameFiles(Path.Combine(game, "game.exe")), "");
            Directory.Delete(game, true);

            // Windows Developer Mode (WinDevMode.cs): the registry value read as Windows does, the notice only when off,
            // the same key and value as larp's (background.rs), and the command the button runs is larp's.
            Same("windev: read", "" + WinDevMode.Read(1) + WinDevMode.Read(0) + WinDevMode.Read(null) + WinDevMode.Read("1"), "TrueFalseFalseFalse");
            Same("windev: notice", "" + WinDevMode.Notice(false) + WinDevMode.Notice(true) + WinDevMode.Notice(null), "TrueFalseFalse");
            Same("windev: said", WinDevMode.Said(0).Contains("is on") + " " + WinDevMode.Said(2).Contains("left off") + " " + WinDevMode.Said(-1).Contains("left off") + " " + WinDevMode.Said(1).Contains("For developers"), "True True True True");
            Same("windev: the line says how to undo it", "" + WinDevMode.Text.Contains("For developers") + WinDevMode.Help.Contains("For developers") + WinDevMode.Help.Contains(WinDevMode.Value), "TrueTrueTrue");
            {
                string root = args.Length > 0 ? args[0] : ".";
                string rs = File.ReadAllText(Path.Combine(root, @"crates\larp-gpu\src\background.rs"));
                string main = File.ReadAllText(Path.Combine(root, @"apps\larp\src\main.rs"));
                Same("windev: larp's key and value", "" + rs.Contains("r\"" + WinDevMode.Key + "\"") + rs.Contains("\"" + WinDevMode.Value + "\""), "TrueTrue");
                Same("windev: larp windows-dev-mode", "" + main.Contains("WindowsDevMode =>"), "True");
            }

            // The shader heap step before every Play: run on NVIDIA cards (and when no card was found), not on others.
            Same("heap: checked on", "" + MainForm.HeapCheck("NVIDIA GeForce RTX 5080") + MainForm.HeapCheck("NVIDIA GeForce GTX 1080 Ti") + MainForm.HeapCheck(null)
                + MainForm.HeapCheck("AMD Radeon RX 7900 XTX") + MainForm.HeapCheck("Intel(R) Arc(TM) A770 Graphics"), "TrueTrueTrueFalseFalse");
            // larp nvprofile's code -> asked: only for 2 (needs administrator rights), and not after a No.
            Same("heap: asked for codes 0 / 1 / 2 / 3 / -1",
                "" + MainForm.HeapAskNow(0, "") + MainForm.HeapAskNow(1, "") + MainForm.HeapAskNow(2, "") + MainForm.HeapAskNow(3, "") + MainForm.HeapAskNow(-1, ""), "FalseFalseTrueFalseFalse");
            Same("heap: asked again after set / declined / an old value",
                "" + MainForm.HeapAskNow(2, "set") + MainForm.HeapAskNow(2, "declined") + MainForm.HeapAskNow(2, "none"), "TrueFalseTrue");
            // What is kept: done only on 0 (set) and 3 (nothing to do); else not done, with the code.
            Func<string, int, bool, string> kept = MainForm.HeapKept;
            Same("heap: kept after 0 / 3", kept("", 0, false) + "|" + kept("failed 1", 0, false) + "|" + kept("", 3, false) + "|" + kept("set", 3, false), "set|set|none|none");
            // Asked: No (2), Windows' question cancelled (-1), a failure after Yes (1), no end in 60 s (-2): declined, with the code.
            Same("heap: kept after a question",
                kept("", 2, true) + "|" + kept("set", -1, true) + "|" + kept("", 1, true) + "|" + kept("failed 1", -2, true) + "|" + kept("declined 2", 2, true),
                "declined 2|declined -1|declined 1|declined -2|declined 2");
            // Not asked and not done: a failure (never "set" kept while it fails); a No stays as it is.
            Same("heap: kept after a failure without a question",
                kept("set", 1, false) + "|" + kept("", -1, false) + "|" + kept("none", -2, false) + "|" + kept("declined -1", 2, false) + "|" + kept("declined", 1, false),
                "failed 1|failed -1|failed -2|declined -1|declined");
            // Asked again only where it needs the rights and no No is kept (the 1.3 pre launcher's bare "declined" too).
            Same("heap: asked after failed / declined with a code / old declined",
                "" + MainForm.HeapAskNow(2, "failed 1") + MainForm.HeapAskNow(2, "declined 2") + MainForm.HeapAskNow(2, "declined -1") + MainForm.HeapAskNow(2, "declined") + MainForm.HeapAskNow(1, "failed 1"),
                "TrueFalseFalseFalseFalse");
            // A whole Play: No, then the next Plays go on without asking, the mark stays; the button's Yes sets it and the mark goes.
            string state = kept("", 2, true);
            bool askedAgain = MainForm.HeapAskNow(2, state);
            state = kept(state, 2, false);
            string mark = "" + MainForm.HeapUnset(state);
            state = kept(state, 0, true);   // Advanced > Set NVIDIA shader heap (admin): Yes, larp nvprofile 0
            Same("heap: No, next Play, then the button", askedAgain + " " + mark + " " + state + " " + MainForm.HeapUnset(state) + " " + MainForm.HeapAskNow(2, state), "False True set False True");
            // The button's retry that fails again stays declined, with the new code.
            Same("heap: the button fails again", kept("declined 2", -1, true) + " " + kept("declined 2", 1, true), "declined -1 declined 1");
            Same("heap: mark", "" + MainForm.HeapUnset("") + MainForm.HeapUnset("set") + MainForm.HeapUnset("none") + MainForm.HeapUnset("declined 2") + MainForm.HeapUnset("failed -2") + MainForm.HeapUnset(null),
                "FalseFalseFalseTrueTrueFalse");
            // In words, for the run's log and system.txt.
            Same("heap: words",
                string.Join("|", new string[] { MainForm.HeapWord("set", true), MainForm.HeapWord("none", true), MainForm.HeapWord("declined -1", true), MainForm.HeapWord("failed 1", true),
                    MainForm.HeapWord("declined", true), MainForm.HeapWord("", true), MainForm.HeapWord("set", false) }),
                "set|nothing to set (no NVIDIA driver settings)|NOT set, declined (larp nvprofile code -1)|NOT set, failed (larp nvprofile code 1)"
                + "|NOT set, declined (larp nvprofile code ?)|not checked yet (Play checks it)|not an NVIDIA card (not checked)");
            Same("heap: log line", MainForm.HeapLog(2, true, "declined 2") + "\n" + MainForm.HeapLog(0, false, "set"),
                "# NVIDIA shader heap: larp nvprofile code 2, the player was asked; NOT set, declined (larp nvprofile code 2)\n# NVIDIA shader heap: larp nvprofile code 0; set");
            Same("heap: said", MainForm.HeapSaid(0, false) + "|" + MainForm.HeapSaid(3, false) + "|" + MainForm.HeapSaid(2, false).Substring(0, 52),
                "||NVIDIA shader heap left at the driver's default (can");
            Same("heap: said after a question", MainForm.HeapSaid(2, true).Substring(0, 80) + "|" + (MainForm.HeapSaid(-1, true) == MainForm.HeapSaid(2, true)) + "|" + MainForm.HeapSaid(-2, false).Substring(0, 60),
                "NVIDIA shader heap left at the driver's default (administrator rights not given)|True|NVIDIA shader heap: larp nvprofile did not end within 60 s (");

            // Preparing shaders before Play: auto asks larp whether anything is stale (--if-needed: a first install,
            // a larp, game or driver update, other switches, new pipelines; larp's stamp decides), on checks all,
            // off and no game picked skip it.
            Func<bool?, string> said = b => b.HasValue ? (b.Value ? "if-needed" : "full") : "skip";
            Same("prepare: auto / on / off / no game",
                said(Prepare.Before("auto", true)) + " " + said(Prepare.Before("on", true)) + " " + said(Prepare.Before("off", true)) + " " + said(Prepare.Before("auto", false)),
                "if-needed full skip skip");
            Same("prepare: a value no list has is auto", said(Prepare.Before("sometimes", true)), "if-needed");
            Func<string, string> line = l => { long d, t, left; string ph; return Prepare.Progress(l, out d, out t, out ph, out left) ? d + "/" + t + " " + ph + " " + left : "-"; };
            Same("prepare: progress lines", line("progress 50/200 pipelines 3725") + "|" + line("progress 0/0 list 0") + "|" + line("precompile: up to date") + "|" + line("progress x/2 shaders 1") + "|" + line("progress 1/2 shaders"),
                "50/200 pipelines 3725|0/0 list 0|-|-|-");
            // `?`: larp has no estimate yet (-1); a negative number is no line.
            Same("prepare: progress lines without a time", line("progress 0/0 list ?") + "|" + line("progress 9/90 pipelines ?") + "|" + line("progress 9/90 pipelines -5"), "0/0 list -1|9/90 pipelines -1|-");
            Same("prepare: phases", Prepare.Phase("shaders") + "|" + Prepare.Phase("pipelines") + "|" + Prepare.Phase("list"), "Translating the game's shaders|Making pipelines|Checking what changed");
            Same("prepare: counts", Prepare.Count(1200, 83000, "about 6 min left") + "|" + Prepare.Count(0, 0, "x"), "1,200 of 83,000  \u00b7  about 6 min left|");
            // The time left in words, rounded: minutes, 5 minutes from 15, 10 minutes from an hour.
            Func<double, string> words = sec => Countdown.Words(Countdown.Round(sec));
            Same("prepare: time in words", string.Join("|", new string[] { words(0), words(-40), words(59), words(61), words(400), words(890), words(1000), words(3400), words(3500), words(4800), words(4850), words(10800) }),
                "under a minute left|under a minute left|under a minute left|about 1 min left|about 7 min left|about 15 min left|about 15 min left|about 55 min left|about 1 h left|about 1 h 20 min left|about 1 h 20 min left|about 3 h left");
            // The countdown: nothing said before larp's first estimate; then it counts down by itself between estimates,
            // follows a new estimate over some seconds (not at once), never goes up by one step, never says 0.
            Countdown cd = new Countdown();
            List<string> seen = new List<string>();
            seen.Add(cd.Say(0, -1));
            seen.Add(cd.Say(0.5, 400));
            seen.Add(cd.Say(60.5, -1));
            seen.Add(cd.Say(61, 1000));          // a sudden new estimate: moved by a few percent only
            for (double t = 61.5; t < 120; t += 0.5) cd.Say(t, (long)(1000 - (t - 61)));
            seen.Add(cd.Say(120, 941));          // half a minute or more later: well toward it
            seen.Add(cd.Say(5000, -1));          // long past its end, work still going: never 0
            Same("prepare: countdown", string.Join("|", seen.ToArray()),
                "working out the time left|about 7 min left|about 6 min left|about 6 min left|about 14 min left|under a minute left");
            Countdown flick = new Countdown();
            flick.Say(0, 420);
            Same("prepare: no flicking up by a step", flick.Say(1, 480) + "|" + flick.Say(2, 480) + "|" + flick.Say(80, 900), "about 7 min left|about 7 min left|about 15 min left");

            // settings.ini: the file's other lines stay; F10's change comes in; the rows go out.
            string dir = Path.Combine(Path.GetTempPath(), "larp-launcher-test-" + Guid.NewGuid().ToString("N"));
            string ini = Path.Combine(dir, @"7952987A\settings.ini");
            try
            {
                // No file yet: one is made with the rows.
                Settings.Push(Stored("synced", "1", "upscaler", "fsr"), opts, ini);
                Same("a new settings.ini", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "[picture]|prepare_shaders = auto|upscaler_auto_exposure = off|frame_generator = default|vram_limit = off|ds_lightbar = default|ds_haptics = on|ds_trigger_strength = 100%|ds_triggers = default|pad_first_person_hold = off|pad_rumble = on|button_prompts = auto|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|texture_detail = full|exposure = 0.0|upscaler_sharpening = off|vignette = on|first_person = off|frame_rate = 60|frame_pacing = off|frame_generation = off|scaling_mode = default|upscaler_mode = performance|upscaler = fsr|hdr_tonemap = off|resolution = auto|");
                File.WriteAllText(ini, "; larp's settings\n[picture]\nupscaler = dlss-rr ; mine\nupscaler_mode = default\nframe_rate = 40\ngamma = 12\ntexture_detail = 0.25\n[untested]\nwater_quality = high\n");
                Store s = Stored("synced", "1", "upscaler_mode", "quality", "fps", "60");
                Settings.Pull(s, opts, ini);
                Same("pulled", s.Get("upscaler", "") + "," + s.Get("rr", "") + "," + s.Get("upscaler_mode", "") + "," + s.Get("fps", "") + "," + s.Get("textures", "-"), "dlss,on,quality,40,-");
                s.Set("framegen", "2x");
                Settings.Push(s, opts, ini);
                Same("pushed", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "; larp's settings|[picture]|prepare_shaders = auto|upscaler_auto_exposure = off|frame_generator = default|vram_limit = off|ds_lightbar = default|ds_haptics = on|ds_trigger_strength = 100%|ds_triggers = default|pad_first_person_hold = off|pad_rumble = on|button_prompts = auto|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|exposure = 0.0|upscaler_sharpening = off|vignette = on|first_person = off|frame_pacing = off|frame_generation = 2x|scaling_mode = default|hdr_tonemap = off|resolution = auto|upscaler = dlss-rr ; mine|upscaler_mode = quality|frame_rate = 40|gamma = 12|texture_detail = full|[untested]|water_quality = high|");
                DateTime written = File.GetLastWriteTimeUtc(ini);
                Settings.Push(s, opts, ini);
                Same("nothing changed, nothing written", File.GetLastWriteTimeUtc(ini).Ticks.ToString(), written.Ticks.ToString());
                // The game's language (1.4): a line only when picked, taken out again at auto; no line reads as auto.
                s.Set("game_language", "fr-FR");
                Settings.Push(s, opts, ini);
                Same("game language: picked is written", GameIni.Read(ini).ContainsKey("game_language") ? GameIni.Read(ini)["game_language"] : "(none)", "fr-FR");
                Store lang = Stored("synced", "1", "game_language", "de-DE");
                Settings.Pull(lang, opts, ini);
                Same("game language: pulled", Settings.Value(lang, opts, "game_language"), "fr-FR");
                s.Set("game_language", "auto");
                Settings.Push(s, opts, ini);
                Same("game language: auto takes the line out", GameIni.Read(ini).ContainsKey("game_language").ToString(), "False");
                Settings.Pull(lang, opts, ini);
                Same("game language: no line reads as auto", Settings.Value(lang, opts, "game_language"), "auto");
                // 1.3: the haptics' old default (off, written by every earlier Play) becomes on once, in the file
                // too; an off chosen after that stays.
                File.WriteAllText(ini, "[picture]\nds_haptics = off\n");
                Store carried = Stored("synced", "1", "ds_haptics", "off");
                Settings.Pull(carried, opts, ini);
                Same("haptics carried on", Settings.Value(carried, opts, "ds_haptics") + "," + GameIni.Read(ini)["ds_haptics"] + "," + carried.Get("haptics_on_13", ""), "on,on,1");
                File.WriteAllText(ini, "[picture]\nds_haptics = off\n");
                Settings.Pull(carried, opts, ini);
                Same("haptics off again stays off", Settings.Value(carried, opts, "ds_haptics") + "," + GameIni.Read(ini)["ds_haptics"], "off,off");
                Store fresh = Stored("synced", "1");
                Same("haptics on for a new player", Settings.Value(fresh, opts, "ds_haptics"), "on");
                // RT denoiser clarity is gone: its line is taken out of settings.ini once, with its comment and a
                // launcher.log line; other keys and comments are left alone; after that the file is not touched for it.
                File.WriteAllText(ini, "; larp's settings\n[picture]\nframe_rate = 60\n\n; RT denoiser clarity. How reflections are cleaned up.\n; Values: default, off, crisp.\nrt_clarity = crisp\n\n; Haptics.\nds_haptics = off\n");
                Store crisp = Stored("synced", "1", "haptics_on_13", "1", "rt_clarity", "crisp");
                Settings.Pull(crisp, opts, ini, false);
                Same("clarity: --print-env writes and remembers nothing", GameIni.Read(ini).ContainsKey("rt_clarity") + "," + crisp.Get("clarity_removed", ""), "True,");
                Settings.Pull(crisp, opts, ini);
                string clarityLog = Path.Combine(Store.LogDir, "launcher.log");
                Same("clarity dropped", File.ReadAllText(ini).Replace("\r", "").Replace("\n", "|") + crisp.Get("clarity_removed", ""), "; larp's settings|[picture]|frame_rate = 60||; Haptics.|ds_haptics = off|1");
                Same("clarity dropped: logged", (File.Exists(clarityLog) && File.ReadAllText(clarityLog).Contains("RT denoiser clarity was removed")).ToString(), "True");
                File.WriteAllText(ini, "[picture]\nrt_clarity = max\n");
                Settings.Pull(crisp, opts, ini);
                Same("clarity dropped once only", GameIni.Read(ini)["rt_clarity"], "max");
                Store noKey = Stored("synced", "1");
                File.WriteAllText(ini, "[picture]\nds_haptics = on\n");
                DateTime untouched = File.GetLastWriteTimeUtc(ini);
                Settings.Pull(noKey, opts, ini);
                Same("clarity: no key, file untouched, flag set", File.ReadAllText(ini).Replace("\r", "").Replace("\n", "|") + (File.GetLastWriteTimeUtc(ini) == untouched) + noKey.Get("clarity_removed", ""), "[picture]|ds_haptics = on|True1");
                // 1.4.1: 1.4's written default, smooth pacing, becomes off once (launcher.ini and settings.ini) with a
                // launcher.log line; smooth chosen after that stays; cap (a player's choice) is left alone.
                File.WriteAllText(ini, "[picture]\nframe_pacing = smooth\nrt_clarity = crisp\n");
                Store smooth = Stored("synced", "1", "clarity_removed", "1", "pacing", "smooth");
                Settings.Pull(smooth, opts, ini);
                Same("pacing carried off", Settings.Value(smooth, opts, "pacing") + "," + GameIni.Read(ini)["frame_pacing"] + "," + GameIni.Read(ini)["rt_clarity"] + "," + smooth.Get("pacing_off_141", ""), "off,off,crisp,1");
                Same("pacing carried off: logged", File.ReadAllText(clarityLog).Contains("Frame pacing set to Off").ToString(), "True");
                File.WriteAllText(ini, "[picture]\nframe_pacing = smooth\n");
                Settings.Pull(smooth, opts, ini);
                Same("pacing smooth again stays smooth", Settings.Value(smooth, opts, "pacing") + "," + GameIni.Read(ini)["frame_pacing"], "smooth,smooth");
                File.WriteAllText(ini, "[picture]\nframe_pacing = cap\n");
                Store capped = Stored("synced", "1", "pacing", "cap");
                Settings.Pull(capped, opts, ini);
                Same("pacing cap kept", Settings.Value(capped, opts, "pacing") + "," + GameIni.Read(ini)["frame_pacing"] + "," + capped.Get("pacing_off_141", ""), "cap,cap,1");
                // 1.3 (owner): the controller's camera button held for first person, a Controls row, off by default;
                // On goes to settings.ini as pad_first_person_hold, and F10's change comes back in.
                Opt hold = Array.Find(opts, o => o.Key == "pad_first_person_hold");
                Same("view hold: its row", hold.Group + "," + hold.Otherwise + "," + string.Join("/", hold.Values) + "," + hold.Ini, "Controls,off,off/on,pad_first_person_hold");
                File.WriteAllText(ini, "[picture]\n");
                Settings.Push(Stored("synced", "1", "pad_first_person_hold", "on"), opts, ini);
                Same("view hold: on written", GameIni.Read(ini)["pad_first_person_hold"], "on");
                File.WriteAllText(ini, "[picture]\n");
                Settings.Push(Stored("synced", "1"), opts, ini);
                Same("view hold: off by default", GameIni.Read(ini)["pad_first_person_hold"], "off");
                File.WriteAllText(ini, "[picture]\npad_first_person_hold = on\n");
                Store held = Stored("synced", "1");
                Settings.Pull(held, opts, ini);
                Same("view hold: F10's on pulled", Settings.Value(held, opts, "pad_first_person_hold"), "on");
                // Ray Reconstruction is its own row; settings.ini keeps it as upscaler = dlss-rr.
                Func<string, string, string> rrPush = (upscaler, rr) => { File.WriteAllText(ini, "[picture]\nupscaler = dlss\n"); Settings.Push(Stored("synced", "1", "upscaler", upscaler, "rr", rr), opts, ini); return GameIni.Read(ini)["upscaler"]; };
                Same("rr on with dlss", rrPush("dlss", "on"), "dlss-rr");
                Same("rr off with dlss", rrPush("dlss", "off"), "dlss");
                Same("rr on with fsr", rrPush("fsr", "on"), "fsr");
                // The HDR tone mapper (1.3): the row writes F10's hdr_tonemap, and F10's choice comes in.
                File.WriteAllText(ini, "[picture]\nhdr_tonemap = off\n");
                Settings.Push(Stored("synced", "1", "hdr", "on", "hdr_tonemap", "aces"), opts, ini);
                Same("tone mapper pushed", GameIni.Read(ini)["hdr_tonemap"], "aces");
                File.WriteAllText(ini, "[picture]\nhdr_tonemap = renodrt\n");
                Store mapped = Stored("synced", "1", "hdr", "on");
                Settings.Pull(mapped, opts, ini);
                Same("tone mapper: F10's pulled / default", Settings.Value(mapped, opts, "hdr_tonemap") + "," + Settings.Value(Stored("synced", "1"), opts, "hdr_tonemap"), "renodrt,off");
                Store old = Stored("synced", "1", "upscaler", "dlss-rr");
                File.WriteAllText(ini, "[picture]\nupscaler_mode = quality\n");
                Settings.Pull(old, opts, ini);
                // F10's size, any WxH, comes in from the file.
                File.WriteAllText(ini, "[picture]\nresolution = 3200x1800\n");
                Store sized = Stored("synced", "1", "resolution", "2560x1440");
                Settings.Pull(sized, opts, ini);
                Same("F10's custom size pulled", sized.Get("resolution", ""), "3200x1800");
                // 1.4: Frame pacing, Off by default (1.4.1; Smooth before), has no frame-rate cap; the Frame rate cap row is greyed out until
                // it is Cap (F10's cap comes in), and its value still goes to settings.ini for Cap.
                File.WriteAllText(ini, "[picture]\nframe_pacing = cap\nframe_rate = 30\n");
                Store paced = Stored("synced", "1");
                Settings.Pull(paced, opts, ini);
                Opt[] pacedRows = Settings.Options();
                Same("pacing: F10's cap pulled, the cap row offered", Settings.Value(paced, pacedRows, "pacing") + "," + Settings.Value(paced, pacedRows, "fps") + "," + (Settings.Paced(pacedRows, paced) ?? "(offered)"), "cap,30,(offered)");
                paced.Set("pacing", "off");
                Same("pacing: off greys the cap row out (the window's greyed-row rule)", Settings.Paced(pacedRows, paced) + "|" + HelpText.Why(Array.Find(pacedRows, o => o.Key == "fps"), paced), Settings.FpsNeedsCap + "|" + Settings.FpsNeedsCap);
                paced.Set("pacing", "smooth");
                Same("pacing: smooth offers the cap row (larp holds caps other than 60 in smooth)", Settings.Paced(pacedRows, paced) ?? "(offered)", "(offered)");
                Settings.Push(paced, pacedRows, ini);
                Same("pacing: smooth written, the cap kept", GameIni.Read(ini)["frame_pacing"] + "," + GameIni.Read(ini)["frame_rate"], "smooth,30");
                Same("pacing: off by default", Settings.Value(Stored("synced", "1"), pacedRows, "pacing"), "off");
                // After the once-only move to off (pacing_off_141), a settings.ini that says smooth (F10's) keeps it.
                File.WriteAllText(ini, "[picture]\nframe_pacing = smooth\n");
                Store keptSmooth = Stored("synced", "1", "pacing_off_141", "1");
                Settings.Pull(keptSmooth, pacedRows, ini);
                Same("pacing: the file's smooth kept", Settings.Value(keptSmooth, pacedRows, "pacing"), "smooth");
                // RC4.1: the upscalers' auto exposure, off by default; F10's on comes in.
                File.WriteAllText(ini, "[picture]\nupscaler_auto_exposure = on\n");
                Store exposed = Stored("synced", "1");
                Settings.Pull(exposed, opts, ini);
                Same("upscaler auto exposure: F10's on pulled / default", Settings.Value(exposed, opts, "upscaler_auto_exposure") + "," + Settings.Value(Stored("synced", "1"), opts, "upscaler_auto_exposure"), "on,off");
                Same("an older store's dlss-rr", old.Get("upscaler", "") + "," + old.Get("rr", ""), "dlss,on");
                File.WriteAllText(ini, "[picture]\nupscaler = dlss\n");
                Settings.Pull(old, opts, ini);
                Same("F10 turned rr off", old.Get("upscaler", "") + "," + old.Get("rr", ""), "dlss,off");
                // An older launcher's store (variables: the file never had its choices): its choices win once.
                File.WriteAllText(ini, "[picture]\nupscaler = fsr\nupscaler_mode = default\nframe_rate = 40\n");
                s = Stored("upscaler", "dlss", "upscaler_mode", "0.5", "textures", "1", "framegen", "dlss-3x", "sharpening", "menu");
                Settings.Pull(s, opts, ini);
                Settings.Push(s, opts, ini);
                Same("an older launcher's choices", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "[picture]|prepare_shaders = auto|upscaler_auto_exposure = off|frame_generator = dlss|vram_limit = off|ds_lightbar = default|ds_haptics = on|ds_trigger_strength = 100%|ds_triggers = default|pad_first_person_hold = off|pad_rumble = on|button_prompts = auto|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|texture_detail = 1 level down|exposure = 0.0|upscaler_sharpening = off|vignette = on|first_person = off|frame_pacing = off|frame_generation = 3x|scaling_mode = default|hdr_tonemap = off|resolution = auto|upscaler = dlss|upscaler_mode = performance|frame_rate = 40|");
                // From then on the file's (F10's) value comes in. (No rr choice in the old store: Ray Reconstruction's default,
                // off since 1.4 as in 1.2.4.)
                File.WriteAllText(ini, File.ReadAllText(ini).Replace("upscaler = dlss\r\n", "upscaler = off\r\n"));
                Settings.Pull(s, opts, ini);
                Same("F10's change after that", s.Get("upscaler", ""), "off");
                // Ray tracing: each choice's keys; Auto writes nothing; the file's keys name the choice again. Every preset
                // in a player's run too (1.4: the structures are not held); a mix set in F10 is Custom, left alone.
                string rt = Path.Combine(dir, @"rt\settings.ini");
                Opt[] rays = Array.FindAll(opts, o => o.Key == "raytracing");
                Func<string, string> chosen = delegate(string choice)
                {
                    Settings.Push(Stored("raytracing", choice, "extra", "DEV=1"), rays, rt);
                    Store back = Stored("synced", "1");
                    Settings.Pull(back, rays, rt);
                    return (File.Exists(rt) ? File.ReadAllText(rt).Replace("\r\n", "|") : "(no file)") + " -> " + back.Get("raytracing", "");
                };
                const string allDefault = "[picture]|rt_lod_light_shadows = default|rt_dynamic_shadows = default|bvh_quality = default|rt_local_shadows = default|rt_directional_shadows = default| -> auto";
                Same("ray tracing auto, no file", chosen("auto"), "(no file) -> auto");
                Same("ray tracing ultra", chosen("ultra"), "[picture]|rt_lod_light_shadows = on|rt_dynamic_shadows = on|bvh_quality = ultra|rt_local_shadows = low|rt_directional_shadows = low| -> ultra");
                Same("ray tracing high", chosen("high"), "[picture]|rt_lod_light_shadows = on|rt_dynamic_shadows = on|bvh_quality = high|rt_local_shadows = low|rt_directional_shadows = low| -> high");
                Same("ray tracing medium", chosen("medium"), "[picture]|rt_lod_light_shadows = default|rt_dynamic_shadows = default|bvh_quality = medium|rt_local_shadows = low|rt_directional_shadows = low| -> medium");
                Same("ray tracing low", chosen("low"), "[picture]|rt_lod_light_shadows = off|rt_dynamic_shadows = default|bvh_quality = low|rt_local_shadows = low|rt_directional_shadows = low| -> low");
                Same("ray tracing auto, over low", chosen("auto"), allDefault);
                // A player's run: Ultra, High and Medium are a player's since 1.4 (1.3.1 to 1.3.3 ran them as Auto).
                foreach (string preset in new string[] { "ultra", "high", "medium" })
                {
                    chosen("auto");
                    Settings.Push(Stored("raytracing", preset), rays, rt);
                    Store player = Stored("synced", "1");
                    Settings.Pull(player, rays, rt);
                    Same("ray tracing " + preset + ", a player's run", player.Get("raytracing", ""), preset);
                }
                Settings.Push(Stored("raytracing", "low"), rays, rt);
                Same("ray tracing low, a player's run", File.ReadAllText(rt).Replace("\r\n", "|"), "[picture]|rt_lod_light_shadows = off|rt_dynamic_shadows = default|bvh_quality = low|rt_local_shadows = low|rt_directional_shadows = low|");
                chosen("auto");
                // A mix from the F10 menu is Custom, and Play leaves it alone: in a player's run as in a developer's.
                foreach (Store mix in new Store[] { Stored("synced", "1", "raytracing", "ultra"), Stored("synced", "1", "raytracing", "ultra", "extra", "DEV=1") })
                {
                    File.WriteAllText(rt, "[untested]\r\nrt_local_shadows = high\r\nbvh_quality = low\r\n");
                    Settings.Pull(mix, rays, rt);
                    Settings.Push(mix, rays, rt);
                    Same("ray tracing custom " + mix.Get("extra", "(a player's run)"), mix.Get("raytracing", "") + " " + File.ReadAllText(rt).Replace("\r\n", "|"), "custom [untested]|rt_local_shadows = high|bvh_quality = low|");
                }
                // A player's F10 values outside every preset (sun shadows High, lamp shadows Ultra) are Custom too: kept.
                File.WriteAllText(rt, "[untested]\r\nrt_directional_shadows = high\r\nrt_local_shadows = ultra\r\n");
                Store f10 = Stored("synced", "1", "raytracing", "high");
                Settings.Pull(f10, rays, rt);
                Settings.Push(f10, rays, rt);
                Same("ray tracing, a player's F10 values kept", f10.Get("raytracing", "") + " " + File.ReadAllText(rt).Replace("\r\n", "|"), "custom [untested]|rt_directional_shadows = high|rt_local_shadows = ultra|");
                // No preset sets the old sun-shadow floor switch.
                foreach (string other in new string[] { "auto", "ultra", "high", "medium", "low", "custom" })
                    Same("env, ray tracing " + other, Env(Stored("raytracing", other), opts).Contains("SUN_FLOOR").ToString(), "False");

                // A pick in any window stays: after the window closes (the main window reads settings.ini again),
                // in a window opened again, and in a launcher started again. (1.2.x: MVFG picked in Advanced was
                // AMD FSR again after Close, the file's old value: Advanced did not write the file.)
                string shared = Path.Combine(dir, @"shared\settings.ini");
                Directory.CreateDirectory(Path.GetDirectoryName(shared));
                File.WriteAllText(shared, "[picture]\r\nframe_generator = fsr\r\nhud_scale = 75%\r\nupscaler = fsr\r\n");
                Store live = Store.Load();
                live.Set("synced", "1");
                Settings.Pull(live, opts, shared);
                foreach (Group g in (Group[])Enum.GetValues(typeof(Group)))   // every page of the sidebar
                {
                    Opt[] rows = Settings.In(opts, g);
                    OptionsPanel window = new OptionsPanel(live, new HelpPane(), 500, rows, delegate { Settings.Push(live, opts, shared); });
                    foreach (Opt o in rows)
                    {
                        if ((o.Ini == null && o.Inis == null) || o.Disabled != null) continue;
                        // The Controls page shows the rows of its mode (Settings.ShownIn): a controller's rows with Controller.
                        live.Set("controls", o.Mode ?? "kbm");
                        // MVFG for the generator; else a value that is not the one shown (not Custom). The window's
                        // list is the row's own, every value.
                        Opt view = o;
                        int at = o.Key == "framegen_by" ? Array.IndexOf(view.Values, "mvfg") : window.Picked(o.Key) == 0 ? 1 : 0;
                        window.Pick(o.Key, at);
                        Settings.Pull(live, opts, shared);
                        OptionsPanel again = new OptionsPanel(live, new HelpPane(), 500, rows, delegate { });
                        Store restarted = Store.Load();
                        Settings.Pull(restarted, opts, shared);
                        Same(o.Key + " picked, window closed and opened / launcher restarted", view.Values[again.Picked(o.Key)] + " / " + o.Of(restarted), view.Values[at] + " / " + view.Values[at]);
                    }
                }
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }

                // Every value of every row that writes settings.ini: chosen, written by Play, read back by a launcher
                // started again, the same value (the rework: every option of every row is selectable and survives a save
                // and a load unchanged). Ray tracing's Custom writes nothing, so it reads back as what the file holds.
                string each = Path.Combine(dir, @"each\settings.ini");
                Directory.CreateDirectory(Path.GetDirectoryName(each));
                foreach (Opt o in opts)
                {
                    if (o.Ini == null && o.Inis == null) continue;
                    foreach (string v in o.Values)
                    {
                        if (v == "custom") continue;
                        if (File.Exists(each)) File.Delete(each);
                        Store chose = Stored("synced", "1", o.Key, v);
                        // Ray Reconstruction is the upscaler key's dlss-rr: with DLSS.
                        Same(o.Key + " = " + v + ": written", Settings.Push(chose, opts, each) ?? "(written)", "(written)");
                        // (The one-time carry-overs of older defaults are done: they are not this test's.)
                        Store back = Stored("synced", "1", "haptics_on_13", "1", "clarity_off_141", "1", "pacing_off_141", "1");
                        Settings.Pull(back, opts, each);
                        Same(o.Key + " = " + v + ": survives a save and a load", o.Of(back), v);
                        if (o.Ini != null && Array.IndexOf(Settings.Unwritten, o.Ini) < 0)
                            Same(o.Key + " = " + v + ": settings.ini holds it", GameIni.Read(each)[o.Ini], v);
                    }
                }
                // The logs button's folder: made if missing; a log file's own folder.
                string logs = Path.Combine(dir, "logs");
                Same("logs folder, missing", Settings.LogFolder(logs) + "," + Directory.Exists(logs), logs + ",True");
                File.WriteAllText(Path.Combine(logs, "larp-1.log"), "");
                Same("logs folder, of a file", Settings.LogFolder(Path.Combine(logs, "larp-1.log")), logs);
            }
            finally { try { Directory.Delete(dir, true); } catch (IOException) { } }

            CarryOverTests(opts);
            KeyBindingsTests(opts, args.Length > 0 ? args[0] : ".");
            // `larp pads`: its lines read, the sidebar's word and the Controls page's line.
            string nl = Environment.NewLine;
            List<Pads.Pad> ds = Pads.Parse("sdl SDL 3.4.22 (X:/pkg/bin/SDL3.dll)" + nl + "pad ps5 sdl DualSense Wireless Controller" + nl + "pad xboxone sdl Xbox Series X Controller" + nl);
            Same("pads: two read", ds.Count + " " + ds[0].Type + "|" + ds[0].Source + "|" + ds[0].Name, "2 ps5|sdl|DualSense Wireless Controller");
            Same("pads: the PlayStation pad named first", Pads.Summary(ds), "DualSense");
            Same("pads: an Xbox pad", Pads.Summary(Pads.Parse("sdl SDL 3.4.22" + nl + "pad xboxone sdl Xbox Wireless Controller")), "Xbox");
            Same("pads: the Edge", Pads.Summary(Pads.Parse("pad ps5 sdl DualSense Edge Wireless Controller")), "DualSense Edge");
            Same("pads: none", Pads.Summary(Pads.Parse("sdl SDL 3.4.22" + nl)), "Keyboard");
            Same("pads: line", Pads.Status(ds, true), "Connected: DualSense Wireless Controller (PlayStation 5), Xbox Series X Controller (Xbox).");
            List<Pads.Pad> nosdl = Pads.Parse("sdl missing SDL3.dll not loaded from X:/pkg/bin/SDL3.dll" + nl + "pad ps4 hid DualShock 4" + nl);
            Same("pads: without SDL3.dll", Pads.Summary(nosdl) + " / " + Pads.Status(nosdl, false), "DualShock 4 / Connected: DualShock 4 (PlayStation 4). Adaptive triggers and haptics are DualSense only. PlayStation controllers need SDL3.dll beside larp.exe.");
            Same("pads: no answer", Pads.Parse(null).Count.ToString(), "0");
            // A DualShock 4 alone greys out the DualSense's rows; with a DualSense too, or none, they stay.
            List<Pads.Pad> ds4 = Pads.Parse("sdl SDL 3.4.22" + nl + "pad ps4 sdl-bluetooth PS4 Controller" + nl);
            Same("pads: DS4 summary and line", Pads.Summary(ds4) + " / " + Pads.Status(ds4, true), "DualShock 4 / Connected: PS4 Controller (PlayStation 4, Bluetooth). Adaptive triggers and haptics are DualSense only.");
            Same("pads: DS4 greys the DualSense rows", (Pads.DualSenseOnly(ds4) != null).ToString(), "True");
            Same("pads: DualSense keeps them", (Pads.DualSenseOnly(ds) != null).ToString() + (Pads.DualSenseOnly(new List<Pads.Pad>()) != null).ToString(), "FalseFalse");
            ds4.AddRange(ds);
            Same("pads: DS4 and DualSense keep them", (Pads.DualSenseOnly(ds4) != null).ToString(), "False");

            // The card: present ones only, an NVIDIA RTX first (an Intel Arc laptop with a docked RTX was held on FSR).
            List<KeyValuePair<string, double>> reg = new List<KeyValuePair<string, double>>();
            reg.Add(new KeyValuePair<string, double>("Intel(R) Arc(TM) A770M Graphics", 16));
            reg.Add(new KeyValuePair<string, double>("NVIDIA GeForce RTX 4070", 12));
            reg.Add(new KeyValuePair<string, double>("NVIDIA GeForce RTX 2060", 6));
            double cardGb;
            Same("card: present RTX over a bigger Arc", Machine.PickCard(reg, new List<string> { "Intel(R) Arc(TM) A770M Graphics", "NVIDIA GeForce RTX 4070" }, out cardGb) + " " + cardGb, "NVIDIA GeForce RTX 4070 12");
            Same("card: an absent RTX is passed over", Machine.PickCard(reg, new List<string> { "Intel(R) Arc(TM) A770M Graphics" }, out cardGb), "Intel(R) Arc(TM) A770M Graphics");
            Same("card: two RTX present, the bigger", Machine.PickCard(reg, new List<string> { "NVIDIA GeForce RTX 2060", "NVIDIA GeForce RTX 4070" }, out cardGb), "NVIDIA GeForce RTX 4070");
            Same("card: no present list, RTX first as before but by memory among them", Machine.PickCard(reg, new List<string>(), out cardGb), "NVIDIA GeForce RTX 4070");

            // MFG Unlocker: the release's SHA256SUMS.txt (v1.7.3's), a name that can't go into a URL, a missing DLL line
            string sums = "004A22747FD00AA0EA906B5D9A6F2F7EF35578631B7F3849DA73CBA811CD1222  MFGUnlocker-v1.7.3.zip" + nl
                + "AE31D1D40AD47C017E7A61C94B40EE828475EBC544BF4A84711C70B7FA46DB7C  MFGUnlocker.dll" + nl;
            string mz, mzs, mds;
            Same("mfg: sums", MfgUnlocker.ParseSums(sums, out mz, out mzs, out mds) + " " + mz + " " + MfgUnlocker.Version(mz) + " " + mzs.Substring(0, 4) + " " + mds.Substring(0, 4),
                "True MFGUnlocker-v1.7.3.zip v1.7.3 004A AE31");
            Same("mfg: odd zip name refused", MfgUnlocker.ParseSums(sums.Replace("v1.7.3.zip", "v1/../x.zip"), out mz, out mzs, out mds).ToString(), "False");
            Same("mfg: no DLL line", MfgUnlocker.ParseSums(sums.Split('\n')[0], out mz, out mzs, out mds).ToString(), "False");

            // VISE: the v0.3.1 release's SHA256SUMS.txt (the Windows runner bundle among the others), an odd name refused
            string vsums = "51bf89faa709dd8a0fb91a3e392993adf425c35bc7b0d08006ea2aa6973b8fa7  VISE-Linux-Runner-Bundle-0.3.1-linux-x64.tar.gz" + nl
                + "daf73a8ae12ce62e2544fc83d1e457f3094874e6bd3243b6e0dc55fd2eeafab6  VISE-Offline-Luau-0.3.1-windows-x64.zip" + nl
                + "22ff9ffba72709a61097597b82c5112a81e2294e123d322492bd9913b0493031  VISE-Runner-Bundle-0.3.1-windows-x64.zip" + nl;
            string vz, vzs;
            Same("vise: sums", Vise.ParseSums(vsums, out vz, out vzs) + " " + vz + " " + Vise.Version(vz) + " " + vzs.Substring(0, 4), "True VISE-Runner-Bundle-0.3.1-windows-x64.zip 0.3.1 22FF");
            Same("vise: odd zip name refused", Vise.ParseSums(vsums.Replace("Bundle-0.3.1-windows", "Bundle-../x-windows"), out vz, out vzs).ToString(), "False");
            Same("vise: no bundle line", Vise.ParseSums(vsums.Split('\n')[0], out vz, out vzs).ToString(), "False");
            // Which of the bundle's files go into bin\vise\ (+ kept if the player has one), which not (-).
            string top = "VISE-Runner-Bundle-0.3.1-windows-x64", picked = "";
            foreach (string e in new string[] { "vise_core.dll", "vise.ini", "xinput1_4.dll", "Install-VISE.cmd", "README.md", "vise-bundle.json", "SHA256SUMS.txt",
                "plugins/vise-menu.asi", "plugins/vise-mnk.asi", "profiles/1.0.2.1.json", "scripts/lib/vise_helpers.luau", "mods/stream/README.txt",
                "licenses/VISE.txt", "tools/vise-manage.py", "sdk/luau/vise.d.luau", "plugins/../xinput1_4.dll", "plugins/", "plugins/x.dll" })
            {
                bool keep;
                string t = Vise.Target(top + "/" + e, top, out keep);
                picked += (t == null ? "-" : t + (keep ? "+" : "")) + " ";
            }
            Same("vise: files", picked.Trim(), @"vise_core.dll vise.ini+ - - - vise-bundle.json - plugins\vise-menu.asi plugins\vise-mnk.asi profiles\1.0.2.1.json scripts\lib\vise_helpers.luau+ mods\stream\README.txt+ licenses\VISE.txt - - - - -");
            bool k;
            Same("vise: another folder refused", (Vise.Target("other/vise_core.dll", top, out k) == null).ToString(), "True");
            // A new plugin: off in VISE's plugins\.disabled\; one the player put somewhere stays there (1.4.0's disabled\ too); a
            // script the player turned off (scripts\.disabled\) is not put back on.
            Same("vise: plugin places", Vise.Place(@"plugins\vise-mnk.asi", r => false) + " " + Vise.Place(@"plugins\vise-mnk.asi", r => r == @"plugins\vise-mnk.asi")
                + " " + Vise.Place(@"plugins\vise-menu.asi", r => false) + " " + Vise.Place(@"plugins\vise-menu.asi", r => r == @"plugins\disabled\vise-menu.asi") + " " + Vise.Place(@"profiles\1.0.2.1.json", r => false)
                + " " + Vise.Place(@"scripts\x.luau", r => r == @"scripts\.disabled\x.luau") + " " + Vise.Place(@"scripts\x.luau", r => false) + " " + Vise.Place(@"scripts\lib\y.luau", r => false),
                @"plugins\.disabled\vise-mnk.asi plugins\vise-mnk.asi plugins\.disabled\vise-menu.asi plugins\disabled\vise-menu.asi profiles\1.0.2.1.json scripts\.disabled\x.luau scripts\x.luau scripts\lib\y.luau");
            // Off by default (owner 12-12; LARP_VISE=0, its proxy stopped too); a stored "on" (picked, or Install) stays on;
            // LARP_VISE=0 typed is off.
            Same("vise: off by default, and off also stops its proxy", Env(new Store(), opts).Contains("LARP_VISE=0") + " " + Env(new Store(), opts).Contains("VISE_DISABLE_BOOTSTRAP=1")
                + " " + Env(Stored("vise", "off"), opts).Contains("VISE_DISABLE_BOOTSTRAP=1") + " " + Env(Stored("vise", "off"), opts).Contains("LARP_VISE=0") + " " + Env(Stored("vise", "on"), opts).Contains("VISE_DISABLE")
                + " " + Env(Stored("vise", "on", "extra", "LARP_VISE=0"), opts).Contains("VISE_DISABLE_BOOTSTRAP=1") + " " + Env(Stored("vise", "on"), opts).Contains("LARP_VISE=1"), "True True True True False True True");
            // 1.3's defaults: the hidden menus off (owner; LARP_GRAPHICS_MENU=1 for on), VISE off, the vignette on as the
            // game ships (settings.ini's vignette = off for off), the render scale the game's own.
            Same("defaults: hidden menus, VISE, vignette, render scale", string.Join(" ", new string[] { Settings.Value(new Store(), opts, "native_menus"), Settings.Value(new Store(), opts, "vise"),
                Settings.Value(new Store(), opts, "vignette"), Settings.Value(new Store(), opts, "taa_scale") }), "off off on default");
            Same("hidden menus: on", Env(Stored("native_menus", "on"), opts).Contains("LARP_GRAPHICS_MENU=1") + " " + Env(Stored("native_menus", "off"), opts).Contains("LARP_GRAPHICS_MENU"), "True False");
            // First Person in the View cycle is not the hidden menus' (larp: LARP_VIEW_FIRST_PERSON=1, off by default):
            // neither On nor Off here sets it.
            Same("hidden menus on: no first person in the View cycle", Env(Stored("native_menus", "on"), opts).Contains("LARP_VIEW_FIRST_PERSON").ToString(), "False");
            Same("hidden menus off: first person in the View cycle untouched", Env(Stored("native_menus", "off"), opts).Contains("LARP_VIEW_FIRST_PERSON").ToString(), "False");
            // The vignette is settings.ini's (the rework): the row sets no variable, which would win over the file and
            // lock F10's row; Off is written to the file, where larp and F10 read it, and F10's change is read back.
            Opt vignette = Array.Find(opts, o => o.Key == "vignette");
            Same("vignette: settings.ini's key, no variable", vignette.Ini + " " + (vignette.Env ?? "(none)") + " " + Env(Stored("vignette", "off"), opts).Contains("LARP_NO_VIGNETTE") + " " + Env(Stored("vignette", "on"), opts).Contains("LARP_NO_VIGNETTE"),
                "vignette (none) False False");
            string vignetteDir = Path.Combine(Path.GetTempPath(), "larp-launcher-vignette-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(vignetteDir);
            try
            {
                string vignetteIni = Path.Combine(vignetteDir, "settings.ini");
                // A choice stored before the rework (launcher.ini's vignette=off, the file without the key) is kept and written.
                File.WriteAllText(vignetteIni, "[picture]\nresolution = auto\n");
                Store storedOff = Stored("synced", "1", "vignette", "off");
                Settings.Pull(storedOff, opts, vignetteIni);
                Settings.Push(storedOff, opts, vignetteIni);
                Same("vignette: a stored Off is written to settings.ini", Settings.Value(storedOff, opts, "vignette") + " " + GameIni.Read(vignetteIni)["vignette"], "off off");
                // F10 turned it on again: the launcher shows On and leaves the file's value.
                File.WriteAllText(vignetteIni, "[picture]\nvignette = on\n");
                Settings.Pull(storedOff, opts, vignetteIni);
                Settings.Push(storedOff, opts, vignetteIni);
                Same("vignette: F10's change is read back", Settings.Value(storedOff, opts, "vignette") + " " + GameIni.Read(vignetteIni)["vignette"], "on on");
            }
            finally { Directory.Delete(vignetteDir, true); }

            BugReportFiles();
            Tests14(opts, args.Length > 0 ? args[0] : ".");

            Console.WriteLine(fails == 0 ? "launcher tests: all pass" : "launcher tests: " + fails + " failed");
            return fails == 0 ? 0 : 1;
        }
    }
}
