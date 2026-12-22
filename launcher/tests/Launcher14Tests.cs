// The 1.4 launcher's logic: updates (version compare, SHA256SUMS, the files kept, the zip's paths, putting files in
// place), Further switches' check (and the known list against larp's sources), the defaults (dots, Reset page, the
// one-time reset), the greyed-out rows, saves (list, back up, restore), the System checks, finding the game, exit
// codes, add-on records, the carry-over's pipelines, the key editor's situations and the bug report's files.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

namespace Larp
{
    static partial class LauncherTests
    {
        static string Temp(string what)
        {
            string d = Path.Combine(Path.GetTempPath(), "larp-launcher-test-" + what + "-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(d);
            return d;
        }

        // A junction at `link` to folder `to` (mklink /J needs no administrator rights); false where it could not be made.
        static bool Junction(string link, string to)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(link));
            System.Diagnostics.ProcessStartInfo i = new System.Diagnostics.ProcessStartInfo("cmd.exe", "/c mklink /J \"" + link + "\" \"" + to + "\"");
            i.UseShellExecute = false; i.CreateNoWindow = true; i.RedirectStandardOutput = true;
            using (System.Diagnostics.Process p = System.Diagnostics.Process.Start(i)) { p.StandardOutput.ReadToEnd(); p.WaitForExit(10000); }
            return Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0;
        }

        static void Tests14(Opt[] opts, string repo)
        {
            UpdateTests();
            NameTests();
            SwitchTests(repo);
            DefaultsTests(opts);
            GreyedTests(opts);
            SavesTests();
            SavesGuardTests();
            SystemTests();
            FinderTests();
            ExitCodeTests(repo);
            AddonTests();
            Misc14Tests(opts);
            ThemeTests(opts, repo);
            LayoutTests(opts);
            ViseTests();
            SaveManagerTests();
            NoDataTests();
            ConsolePresetTests(opts, repo);
            PlacementTests();
            Pr2FixTests();
            CpuLevelTests(opts);
            UpgradeTests(opts);
            R14Tests(opts, repo);
        }

        static void UpdateTests()
        {
            // Versions: tags with v, missing parts as 0, a pre-release's numbers only.
            Same("update: newer", Updates.Newer("v1.4.1", "1.4.0") + " " + Updates.Newer("1.5", "1.4.0") + " " + Updates.Newer("v1.4", "1.4.0") + " " + Updates.Newer("1.3.3", "1.4.0")
                + " " + Updates.Newer("v2.0-rc1", "1.9.9") + " " + Updates.Newer("nonsense", "1.4.0") + " " + Updates.Newer("1.10", "1.9"), "True True False False True False True");
            // SHA256SUMS: sha256sum's lines, two spaces or " *" before the name; the zip's own line only.
            string sha = new string('a', 64), other = new string('B', 64);
            string sums = other + "  other.zip\n" + sha + "  larp-dilih-1.4.zip\r\n# comment\nnot a line\n";
            Same("update: sum", Updates.Sum(sums, "larp-dilih-1.4.zip") + " " + (Updates.Sum(other + " *x.zip", "x.zip") == other) + " " + (Updates.Sum(sums, "missing.zip") ?? "null"), sha.ToUpperInvariant() + " True null");
            // GitHub's answer: the tag, this repository's asset links only, the larp-dilih zip and SHA256SUMS.
            string json = "{\"tag_name\": \"v1.4.1\", \"assets\": [ {\"name\": \"x.zip\", \"browser_download_url\": \"https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/x.zip\"},"
                + " {\"uploader\": {\"id\": 5}, \"size\": 432013312, \"browser_download_url\": \"https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/larp-dilih-1.4.1.zip\"},"
                + " {\"browser_download_url\": \"https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/SHA256SUMS\"},"
                + " {\"browser_download_url\": \"https://evil.example/releases/download/v1.4.1/larp-dilih-evil.zip\"},"
                + " {\"browser_download_url\": \"https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/../v1.4.0/dilih-stable-old.zip\"},"
                + " {\"browser_download_url\": \"https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/dilih-stable-q.zip?x=1\"},"
                + " {\"browser_download_url\": \"http://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/dilih-stable-http.zip\"},"
                + " {\"browser_download_url\": \"https://github.com.evil.example/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/dilih-stable-host.zip\"} ] }";
            Updates.Release r = Updates.Parse(json);
            Same("update: parsed", r.Version + " " + r.Zip + " " + r.Sums + " " + r.Page + " " + r.ZipSize, "1.4.1 larp-dilih-1.4.1.zip SHA256SUMS https://github.com/RicerBoy/DropItLikeItsHot/releases/tag/v1.4.1 432013312");
            // Links read as URLs (1.4 review): only https://github.com/<repo>/releases/download/<this tag>/<name>.
            Same("update: links", (Fetch.ReleaseAsset("https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/a%20b.zip", Updates.Repo, "v1.4.1") ?? "null")
                + "|" + (Fetch.ReleaseAsset("https://github.com:8443/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/a.zip", Updates.Repo, "v1.4.1") ?? "null")
                + "|" + (Fetch.ReleaseAsset("https://user@github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/a.zip", Updates.Repo, "v1.4.1") ?? "null")
                + "|" + (Fetch.ReleaseAsset("https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v1.4.1/x/a.zip", Updates.Repo, "v1.4.1") ?? "null")
                + "|" + (Fetch.ReleaseAsset("https://github.com/Other/DropItLikeItsHot/releases/download/v1.4.1/a.zip", Updates.Repo, "v1.4.1") ?? "null"), "a b.zip|null|null|null|null");
            // Byte caps, the folder check, path parts Windows would change.
            string capped = "";
            try { Fetch.Copy(new MemoryStream(new byte[3000]), new MemoryStream(), 2048, "x.zip"); } catch (InvalidDataException e) { capped = e.Message; }
            Same("update: caps", Fetch.Copy(new MemoryStream(new byte[2048]), new MemoryStream(), 2048, "x") + " " + capped.Contains("refused"), "2048 True");
            Same("update: inside", Fetch.Inside(@"C:\t\new", @"C:\t\new\bin\a.dll") + " " + Fetch.Inside(@"C:\t\new", @"C:\t\new2\a.dll") + " " + Fetch.Inside(@"C:\t\new", @"C:\t\new\..\a.dll") + " " + Fetch.Inside(@"C:\t\new", @"C:\t\new"),
                "True False False False");
            Same("update: no SHA256SUMS asset is refused", Updates.Parse("{\"tag_name\": \"v9\"}").SumsUrl == null ? "no sums" : "sums", "no sums");
            string failed = "";
            try { Updates.Install(new Updates.Release { Version = "9", Zip = "a.zip", ZipUrl = "https://github.com/RicerBoy/DropItLikeItsHot/releases/download/v9/a.zip" }, Temp("noupd"), "x.exe", delegate { }); }
            catch (InvalidDataException e) { failed = e.Message; }
            Same("update: refused without SHA256SUMS", failed.Contains("SHA256SUMS").ToString(), "True");
            // The player's files are kept (when they have one); program files are replaced.
            Func<string, bool, string> keep = (rel, has) => Updates.Keep(rel, has) ? "keep" : "put";
            Same("update: kept", keep(@"data\7952987A\settings.ini", true) + " " + keep(@"data\7952987A\settings.ini", false) + " " + keep(@"bin\bindings.ini", true) + " " + keep(@"bin\mfg\winmm.dll", true)
                + " " + keep(@"bin\vise\scripts\autosave.luau", true) + " " + keep(@"cache\x", true) + " " + keep("launcher.ini", true) + " " + keep("options.ini", true)
                + " " + keep(@"bin\larp.exe", true) + " " + keep("larp-launcher.exe", true) + " " + keep(@"bin\shader-replace\0123456789abcdef.pixel.dxil", true)
                + " " + keep("dilih-stable.exe", true) + " " + keep(@"guides\01-getting-started.txt", true) + " " + keep(@"bin\BUILD.txt", true) + " " + keep(@"bin\licenses\dlss\LICENSE.txt", true),
                "keep put keep keep put keep keep put put put put put put put put");
            // The zip's paths: under its top folder, nothing that leaves it.
            Same("update: entries", (Updates.Entry("larp-dilih-1a/bin/larp.exe") ?? "null") + " " + (Updates.Entry("larp-dilih-1a/") ?? "null") + " " + (Updates.Entry("larp-dilih-1a/../x.dll") ?? "null")
                + " " + (Updates.Entry("top/a/./b") ?? "null") + " " + (Updates.Entry("top/C:/x") ?? "null") + " " + (Updates.Entry("onlyfile") ?? "null")
                + " " + (Updates.Entry("top/bin./x.dll") ?? "null") + " " + (Updates.Entry("top/bin /x.dll") ?? "null") + " " + (Updates.Entry("top/bin/x.dll.") ?? "null"), @"bin\larp.exe null null null null null null null null");
            // Putting in place: replaced files kept in before\, the player's kept, a failure puts everything back.
            string root = Temp("upd"), staged = Path.Combine(root, @"update\new"), before = Path.Combine(root, @"update\before-1.4.0");
            try
            {
                Touch(Path.Combine(root, @"bin\larp.exe"), "old larp", 0);
                Touch(Path.Combine(root, @"bin\bindings.ini"), "my keys", 0);
                Touch(Path.Combine(staged, @"bin\larp.exe"), "new larp", 0);
                Touch(Path.Combine(staged, @"bin\bindings.ini"), "default keys", 0);
                Touch(Path.Combine(staged, @"bin\new.dll"), "new", 0);
                Updates.Apply(staged, root, before, new List<string> { @"bin\larp.exe", @"bin\bindings.ini", @"bin\new.dll" });
                Same("update: applied", File.ReadAllText(Path.Combine(root, @"bin\larp.exe")) + "|" + File.ReadAllText(Path.Combine(root, @"bin\bindings.ini")) + "|" + File.ReadAllText(Path.Combine(root, @"bin\new.dll"))
                    + "|" + File.ReadAllText(Path.Combine(before, @"bin\larp.exe")), "new larp|my keys|new|old larp");
                // Afterwards the replaced program files are deleted, not kept (owner 12-12), only once the update was put in
                // place to the end (its marker; 1.4 review), and a junction in there is removed, never followed.
                Same("update: not cleared without its marker", Updates.Clear(before) + " " + File.Exists(Path.Combine(before, @"bin\larp.exe")), "False True");
                string outside = Path.Combine(root, "outside");
                Touch(Path.Combine(outside, "mine.txt"), "mine", 0);
                bool junction = Junction(Path.Combine(before, "link"), outside);
                File.WriteAllText(Path.Combine(before, Updates.Applied), "1.4.1");
                Same("update: the replaced files deleted", Updates.Clear(before) + " " + Directory.Exists(before) + " " + File.ReadAllText(Path.Combine(root, @"bin\bindings.ini"))
                    + " " + junction + " " + File.Exists(Path.Combine(outside, "mine.txt")), "True False my keys True True");
                Touch(Path.Combine(staged, @"bin\a.dll"), "a2", 0);
                Touch(Path.Combine(root, @"bin\a.dll"), "a1", 0);
                string rolled = "no";
                try { Updates.Apply(staged, root, Path.Combine(root, @"update\before-x"), new List<string> { @"bin\a.dll", @"bin\missing.dll" }); }
                catch (Exception) { rolled = "yes"; }
                Same("update: a failure puts the old files back", rolled + " " + File.ReadAllText(Path.Combine(root, @"bin\a.dll")), "yes a1");
            }
            finally { Directory.Delete(root, true); }
        }

        static void SwitchTests(string repo)
        {
            HashSet<string> known = new HashSet<string> { "LARP_REFLEX", "LARP_DEV", "LARP_HDR_PAPER_WHITE" };
            Func<string, string> check = text => string.Join(" | ", Switches.Check(text, known).ConvertAll(p => p.Line + ": " + p.Text).ToArray());
            Same("switches: fine", check("REFLEX=boost\n# a comment\n\nLARP_DEV=1 hdr_paper_white=200"), "");
            Same("switches: no '='", check("REFLEX=boost\nreflex boost"), "2: no '=': write NAME=value (for example REFLEX=boost)");
            Same("switches: an unknown name", check("REFLX=boost"), "1: LARP_REFLX is not a switch larp knows (a typo?). It is given to the game anyway.");
            Same("switches: no list, no names marked", Switches.Check("ANYTHING=1", new HashSet<string>()).Count.ToString(), "0");
            Same("switches: with", Switches.With("REFLEX=boost SMALL_CARD_TRIM=0\n# keep\nLARP_SMALL_CARD_TRIM=93", "SMALL_CARD_TRIM", "1"), "REFLEX=boost\n# keep\nLARP_SMALL_CARD_TRIM=1");
            // The built-in list is larp's own: every "LARP_..." of its Rust sources (scripts\known-switches.ps1 writes it).
            SortedSet<string> names = new SortedSet<string>(StringComparer.Ordinal);
            foreach (string dir in new string[] { "crates", "apps" })
                foreach (string f in Directory.GetFiles(Path.Combine(repo, dir), "*.rs", SearchOption.AllDirectories))
                    foreach (Match m in Regex.Matches(File.ReadAllText(f), "\"(LARP_[A-Z0-9_]*[A-Z0-9])\"")) names.Add(m.Groups[1].Value);
            string list = File.ReadAllText(Path.Combine(repo, @"launcher\known-switches.txt")).Replace("\r", "").Trim();
            Same("switches: known-switches.txt matches larp's sources (run scripts\\known-switches.ps1)", (list == string.Join("\n", new List<string>(names).ToArray())).ToString(), "True");
            Same("switches: built in", (Switches.Known.Count == names.Count && Switches.Known.Contains("LARP_REFLEX")).ToString(), "True");
        }

        static void DefaultsTests(Opt[] opts)
        {
            // The one-time step: 30 fps -> 60, once, said; the upscaler quality, the Ray tracing row and the rest left
            // alone (owner 12-12: 1.4 keeps the player's 1.3.2 settings).
            Store old = Stored("fps", "30", "upscaler_mode", "balanced", "raytracing", "low", "textures", "1 level down");
            List<string> said = Defaults.ResetOnce(old, opts);
            Same("reset once: what changed", string.Join(" / ", said.ToArray()), "Frame rate cap: 30 fps \u2192 60 fps");
            Same("reset once: values", old.Get("fps", "") + " " + old.Get("upscaler_mode", "") + " " + old.Get("raytracing", "") + " " + old.Get("textures", "") + " " + old.Get(Defaults.Key, ""), "60 balanced low 1 level down done");
            Same("reset once: the note", Defaults.Note(old), "Frame rate cap: 30 fps \u2192 60 fps");
            Same("reset once: the upscaler quality is the player's own", Defaults.ResetOnce(Stored("upscaler_mode", "quality"), opts).Count.ToString(), "0");
            old.Set("fps", "30");
            Same("reset once: only once", Defaults.ResetOnce(old, opts).Count + " " + old.Get("fps", ""), "0 30");
            Store fresh = new Store();
            Same("reset once: a new store, nothing to say, recorded", Defaults.ResetOnce(fresh, opts).Count + " " + fresh.Get(Defaults.Key, "") + " " + Defaults.Note(fresh).Length, "0 done 0");
            Same("reset once: 40 fps is the player's own", Defaults.ResetOnce(Stored("fps", "40"), opts).Count.ToString(), "0");
            Defaults.CloseNote(old);
            Same("reset once: the note closed", Defaults.Note(old), "");
            // Every default is the console's: the row's own; the dot and Reset page by it.
            Opt fps = Array.Find(opts, o => o.Key == "fps"), up = Array.Find(opts, o => o.Key == "upscaler_mode");
            Same("defaults: the console's", Defaults.Of(fps, new Store()) + " " + Defaults.Of(up, new Store()) + " " + Defaults.Of(Array.Find(opts, o => o.Key == "raytracing"), new Store()), "60 performance auto");
            Store moved = Stored("fps", "120", "upscaler_mode", "quality", "hud_scale", "125%");
            Same("defaults: dots", Defaults.Moved(fps, moved) + " " + Defaults.Moved(up, moved) + " " + Defaults.Moved(fps, new Store()), "True True False");
            Same("defaults: screen gradient off has its dot (no row is held)", Defaults.Moved(Array.Find(opts, o => o.Key == "gradient"), Stored("gradient", "off")).ToString(), "True");
            List<string> reset = Defaults.ResetPage(moved, Settings.In(opts, Group.FrameGen));
            Same("defaults: Reset page", string.Join(",", reset.ToArray()) + " " + moved.Get("fps", "") + " " + moved.Get("upscaler_mode", "") + " " + moved.Get("hud_scale", ""), "Frame rate cap 60 quality 125%");
            // The tiers, the Low-end button and the small-card question are gone.
            Same("defaults: no tiers left", (Type.GetType("Larp.Tiers") == null && Type.GetType("Larp.SmallCard") == null).ToString(), "True");
        }

        static void GreyedTests(Opt[] opts)
        {
            Func<string, Store, string> why = (key, st) => HelpText.Why(Array.Find(opts, o => o.Key == key), st) ?? "(active)";
            Same("greyed: RR with FSR", why("rr", Stored("upscaler", "fsr")), "it works with NVIDIA DLSS only, and the Upscaler is AMD FSR.");
            Same("greyed: RR with DLSS", why("rr", Stored("upscaler", "dlss")), "(active)");
            Same("greyed: RR model, RR off", why("rr_model", Stored("upscaler", "dlss", "rr", "off")), "Ray Reconstruction is off.");
            Same("greyed: render scale with an upscaler", why("taa_scale", new Store()).StartsWith("the Upscaler is NVIDIA DLSS") + " " + why("taa_scale", Stored("upscaler", "off")), "True (active)");
            // The tone mapper's files are in no package (rule of 2026-12-15): greyed out with HDR on or off, coming back
            // later; with them (a research folder) only HDR off greys it out.
            if (!ToneMapper.Available())
                Same("greyed: tone mapper not in this version", why("hdr_tonemap", new Store()) + " | " + why("hdr_tonemap", Stored("hdr", "on")), ToneMapper.Later + " | " + ToneMapper.Later);
            Same("tone mapper: later, in plain words", ToneMapper.Later.Contains("coming back in a later version").ToString(), "True");
            {
                Opt toneMapper = Array.Find(opts, o => o.Key == "hdr_tonemap");
                Opt withFiles = new Opt(toneMapper.Group, toneMapper.Key, toneMapper.Label, toneMapper.Otherwise, toneMapper.Values, toneMapper.Names, toneMapper.Hint) { Idle = toneMapper.Idle };
                Func<Store, string> active = st => HelpText.Why(withFiles, st) ?? "(active)";
                Same("greyed: tone mapper with its files, without HDR", active(new Store()) + " " + active(Stored("hdr", "on")), "HDR is off. (active)");
                string dir = Path.Combine(Path.GetTempPath(), "larp-tonemap-files-" + Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(dir);
                try
                {
                    string none = ToneMapper.FilesIn(dir).ToString();
                    File.WriteAllText(Path.Combine(dir, "0123456789abcdef.pixel.dxil"), "");
                    File.WriteAllText(Path.Combine(dir, "0123456789abcdef.pixel.hdr.hlsl"), "");
                    string others = ToneMapper.FilesIn(dir).ToString();
                    File.WriteAllText(Path.Combine(dir, "0123456789abcdef.pixel.hdr.dxil"), "");
                    Same("tone mapper: files", none + " " + others + " " + ToneMapper.FilesIn(dir) + " " + ToneMapper.FilesIn(dir + "-missing"), "False False True False");
                }
                finally { Directory.Delete(dir, true); }
            }
            Same("greyed: HUD rows at 16:9", why("hud_scale", Stored("resolution", "2560x1440")).StartsWith("the Resolution is 16:9") + " " + why("hud_scale", Stored("resolution", "3440x1440")), "True (active)");
            // The frame rate cap works with Cap and Smooth pacing (Smooth: not 60, larp's rule); Off (the default since 1.4.1) is uncapped.
            Same("greyed: frame rate cap with Off only", why("fps", new Store()) + " " + why("fps", Stored("pacing", "smooth")) + " " + why("fps", Stored("pacing", "cap")), Settings.FpsNeedsCap + " (active) (active)");
            Same("pacing: Off by default, settings.ini's frame_pacing", Settings.Value(new Store(), opts, "pacing") + " " + Array.Find(opts, o => o.Key == "pacing").Ini + " " + string.Join(",", Array.Find(opts, o => o.Key == "pacing").Values), "off frame_pacing off,smooth,cap");
            Same("rt clarity: no row (removed)", (Array.Find(opts, o => o.Key == "rt_clarity" || o.Ini == "rt_clarity") == null).ToString(), "True");
            // The help says why first; a greyed row's value still goes to the game (unlike a held one).
            string w, summary, rest;
            List<string> lines;
            bool f10;
            HelpText.For(Array.Find(opts, o => o.Key == "rr"), Stored("upscaler", "fsr"), out w, out summary, out lines, out f10, out rest);
            Same("greyed: the reason first in the help", w + " | " + lines[0], "Does nothing now: it works with NVIDIA DLSS only, and the Upscaler is AMD FSR. | Recommended: Off.");
            // As the window shows them: greyed out, and the dot.
            Store shown = Stored("upscaler", "fsr", "fps", "120");
            OptionsPanel panel = new OptionsPanel(shown, new HelpPane(), 500, Settings.In(opts, Group.Upscaling), delegate { });
            OptionsPanel fg = new OptionsPanel(shown, new HelpPane(), 500, Settings.In(opts, Group.FrameGen), delegate { });
            Same("greyed: in the panel", panel.Greyed("rr") + " " + panel.Greyed("upscaler") + " " + fg.Greyed("fps") + " " + fg.Dotted("fps") + " " + fg.Dotted("framegen") + " " + panel.Dotted("upscaler"), "True False True True False True");
            // A row doing nothing now is dimmed, not disabled (as 1.3.4): Tab reaches it, a screen reader reads why first.
            Same("greyed: still reached and read", panel.Focusable("rr") + " " + panel.Described("rr").StartsWith("Does nothing now: it works with NVIDIA DLSS only") + " " + panel.Focusable("upscaler"), "True True True");
            // The dot's tooltip names the default (as 1.3.4).
            Same("greyed: the dot's tooltip", panel.DotTip("upscaler"), "Not the default (NVIDIA DLSS). A right click puts it back.");
            Same("help: split", HelpText.Split("Short. Second sentence here. Third one.", out rest) + "|" + rest, "Short. Second sentence here.|Third one.");
            Same("help: no cut at a decimal", HelpText.Split("At 0.5 of the size. More.", out rest), "At 0.5 of the size.");
            MouseLookTests(opts, why);
        }

        // Mouse look is 1:1 (owner, 12-12: "only use 1:1"): no row picks it, the Mouse and keyboard help says it; the
        // look and aiming sensitivity rows (1.3.2's) are back as larp scales, writing nothing at 1.0.
        static void MouseLookTests(Opt[] opts, Func<string, Store, string> why)
        {
            Opt mnk = Array.Find(opts, o => o.Key == "mnk"), look = Array.Find(opts, o => o.Key == "mouse_sens"), aim = Array.Find(opts, o => o.Key == "aim_sens");
            Same("mouse look: 1:1 in the Mouse and keyboard help", mnk.Hint.Contains("Mouse look is 1:1") + " " + mnk.Hint.Contains("raw input, no acceleration, no smoothing, no dead zone"), "True True");
            Same("mouse look: no row to pick it", (Array.Find(opts, o => o.Key == "mouse_mode") == null) + " " + Array.Exists(opts, o => o.Env == "LARP_MOUSE_MODE" || o.Env == "LARP_MOUSE_ACCEL"), "True False");
            Same("mouse look: the rows", look.Label + " | " + aim.Label + " | " + look.Group + " " + aim.Group + " " + look.Kind + " " + aim.Kind, "Look sensitivity | Aiming sensitivity | Keyboard Keyboard Slider Slider");
            Same("mouse look: 1.0 by default", Settings.Value(new Store(), opts, "mouse_sens") + " " + Settings.Value(new Store(), opts, "aim_sens") + " " + string.Join("|", look.Names), "1 1 0.1|0.25|0.5|0.75|1.0|1.25|1.5|2.0|3.0");
            Same("mouse look: no name says default", (string.Join("|", look.Names) + string.Join("|", aim.Names)).Contains("default").ToString(), "False");
            // The default writes nothing (no env line, no settings.ini key); another value its variable.
            Same("mouse look: the default writes nothing", Env(new Store(), opts).Contains("LARP_MOUSE_LOOK_SCALE") + " " + Env(new Store(), opts).Contains("LARP_MOUSE_AIM_SCALE") + " " + (look.Ini ?? "-") + " " + (aim.Ini ?? "-"), "False False - -");
            Same("mouse look: the variables", Env(Stored("mouse_sens", "0.5", "aim_sens", "2"), opts).Contains("LARP_MOUSE_LOOK_SCALE=0.5") + " " + Env(Stored("mouse_sens", "0.5", "aim_sens", "2"), opts).Contains("LARP_MOUSE_AIM_SCALE=2"), "True True");
            Same("mouse look: an old stored 'default' is 1.0", Settings.Value(Stored("mouse_sens", "default"), opts, "mouse_sens") + " " + Env(Stored("mouse_sens", "default"), opts).Contains("LARP_MOUSE_LOOK_SCALE"), "1 False");
            Same("mouse look: Controller gives neither", Env(Stored("controls", Settings.PadMode, "mouse_sens", "2", "aim_sens", "0.5"), opts).Contains("LARP_MOUSE_").ToString(), "False");
            // Greyed with Mouse and keyboard off.
            Same("greyed: sensitivity rows, mouse and keyboard off", why("mouse_sens", Stored("mnk", "off")) + " " + why("aim_sens", Stored("mnk", "off")), "Mouse and keyboard is off. Mouse and keyboard is off.");
            Same("greyed: sensitivity rows, mouse and keyboard on", why("mouse_sens", new Store()) + " " + why("aim_sens", new Store()), "(active) (active)");
        }

        static void SavesTests()
        {
            string root = Temp("saves"), data = Path.Combine(root, "data"), backups = Path.Combine(root, "backups");
            string saves = Saves.In(data);
            try
            {
                Same("saves: none", Saves.List(saves).Count.ToString(), "0");
                string failed = "";
                try { Saves.BackUp(saves, backups, DateTime.Now, null); } catch (InvalidOperationException e) { failed = e.Message; }
                Same("saves: nothing to back up", failed.StartsWith("there are no saves").ToString(), "True");
                MakeSave(saves, "SARC0000", "Company Cars", "one", 2);
                MakeSave(saves, "SARC0015", "(Autosave) Company Cars", "twotwo", 1);
                MakeSave(saves, "Player", "Player", "p", 3);
                List<Saves.Slot> slots = Saves.List(saves).FindAll(x => x.IsSlot);
                Same("saves: listed newest first", string.Join(",", slots.ConvertAll(x => x.Name + ":" + x.Shown + ":" + x.Autosave).ToArray()), "SARC0015:(Autosave) Company Cars:True,SARC0000:Company Cars:False");
                DateTime now = new DateTime(2026, 12, 11, 15, 30, 0);
                string b1 = Saves.BackUp(saves, backups, now, null);
                Same("saves: backup name", Path.GetFileName(b1) + " " + Path.GetFileName(Saves.BackupPath(backups, now, null)), "saves-20261211-153000 saves-20261211-153000-2");
                Same("saves: backups listed", Saves.Backups(backups).Count + " " + Saves.Backups(backups)[0].Files, "1 9");
                // Restore: the saves there now kept as a backup of their own, nothing deleted.
                string blob = Path.Combine(slots[1].Version, "0");
                File.WriteAllText(blob, "changed");
                string kept = Saves.Restore(b1, saves, backups, now.AddMinutes(5));
                Same("saves: restored", File.ReadAllText(blob) + " " + File.ReadAllText(Path.Combine(kept, blob.Substring(saves.Length + 1))) + " " + Path.GetFileName(kept),
                    "one changed saves-20261211-153500-before-restore");
                Same("saves: the before-restore backup listed", Saves.Backups(backups).Exists(x => x.Why == "before restore").ToString(), "True");
                Same("saves: the backup kept too", File.Exists(Path.Combine(b1, blob.Substring(saves.Length + 1))).ToString(), "True");
                Same("saves: backups in the user folder", Saves.BackupsDir.StartsWith(Settings.UserDir()) + " " + Saves.SetsDir.StartsWith(Settings.UserDir()), "True True");
            }
            finally { Directory.Delete(root, true); }
        }

        static void SystemTests()
        {
            Func<SystemChecks.Facts, string> judged = f => string.Join(" | ", SystemChecks.Judge(f).ConvertAll(c => c.Name + ":" + c.Level + (c.Fix != null ? ":" + c.Fix : "")).ToArray());
            string root = Temp("system");
            try
            {
                string game = Path.Combine(root, @"game\game_scarlett_master.exe");
                Touch(game, "", 0);
                Touch(Path.Combine(root, @"game\shaders.rpf"), "", 0);
                string larp = Path.Combine(root, @"pkg\bin\larp.exe");
                Touch(larp, "", 0);
                SystemChecks.Facts f = new SystemChecks.Facts { Card = "NVIDIA GeForce RTX 4070", CardGb = 12, Driver = "32.0.15.6614", DriverDate = new DateTime(2026, 10, 1), Now = new DateTime(2026, 12, 11),
                    Larp = larp, GameExe = game, Heap = "set" };
                Same("system: base checks", judged(f), "Graphics driver:OK | Game files:OK | NVIDIA shader heap:OK");
                Same("system: all good", SystemChecks.Summary(SystemChecks.Judge(f)), "All good");
                f.Full = true; f.Hags = 1; f.Present = new List<string> { "Intel(R) UHD Graphics 770", "NVIDIA GeForce RTX 4070" }; f.RamGb = 16; f.CommitGb = 24; f.PageAuto = false;
                f.Free.Add(new KeyValuePair<string, double>("C:", 12)); f.Overlays = SystemChecks.OverlaysIn(new string[] { "explorer", "RTSS", "Discord" }); f.CacheDir = @"C:\x\cache";
                Same("system: full checks", judged(f), "Graphics driver:OK | Game files:OK | NVIDIA shader heap:OK | GPU scheduling:Warning:hags | Graphics for larp:Warning:gpu | RAM:Warning"
                    + " | Page file:Warning:pagefile | Free disk:Warning:clean | Overlays:Warning | Controller remappers:OK | Card memory:OK");
                Same("system: n to fix", SystemChecks.Summary(SystemChecks.Judge(f)), "6 to fix");
                f.GpuPreference = "GpuPreference=2;"; f.Hags = 2; f.PageAuto = true;
                Same("system: fixed", judged(f).Contains("GPU scheduling:OK") + " " + judged(f).Contains("Graphics for larp:OK") + " " + judged(f).Contains("Page file:OK"), "True True True");
                f.Heap = "";
                Same("system: heap not checked yet", judged(f).Contains("NVIDIA shader heap:Not known:heap").ToString(), "True");
                f.CardGb = 7.99;
                Same("system: a small card's suggestion", judged(f).Contains("Card memory:Warning:memory").ToString(), "True");
                // Texture detail for the card: a recommendation with a button that only opens the row (1.4, owner 12-12).
                Func<SystemChecks.Facts, SystemChecks.Check> textures = x => SystemChecks.Judge(x).Find(c => c.Name == "Texture detail");
                Same("system: textures for an 8 GB card", textures(f).Level + " " + textures(f).Fix + " " + textures(f).FixName + " | " + textures(f).Value,
                    "Warning textures Show Texture detail | Full; 2 levels down is recommended for this card (8 GB).");
                f.Textures = "2 levels down";
                Same("system: textures as recommended", textures(f).Level + " " + (textures(f).Fix == null) + " | " + textures(f).Value, "OK True | 2 levels down, as recommended for this card (8 GB).");
                f.Textures = "1 level down";
                f.CardGb = 5.99;
                Same("system: textures for a 6 GB card", textures(f).Level + " | " + textures(f).Value, "Warning | 1 level down; 2 levels down is recommended for this card (6 GB).");
                f.Textures = "2 levels down";
                Same("system: textures lower than recommended", textures(f).Level, "OK");
                f.CardGb = 12; f.Textures = "full";
                Same("system: no texture line for a 12 GB card", (textures(f) == null).ToString(), "True");
                f.CardGb = 7.99;
                Same("system: texture advice", SystemChecks.TextureAdvice(5.99) + "|" + SystemChecks.TextureAdvice(7.99) + "|" + SystemChecks.TextureAdvice(9.4) + "|"
                    + (SystemChecks.TextureAdvice(9.5) ?? "-") + "|" + (SystemChecks.TextureAdvice(0) ?? "-"), "2 levels down|2 levels down|2 levels down|-|-");
                f.DriverDate = new DateTime(2025, 6, 1);
                Same("system: an old driver", judged(f).Contains("Graphics driver:Warning").ToString(), "True");
                f.WinDev = false;
                Same("system: Windows Developer Mode off, a fix", judged(f).Contains("Windows Developer Mode:Warning:windev").ToString(), "True");
                f.WinDev = true;
                Same("system: Windows Developer Mode on", judged(f).Contains("Windows Developer Mode:OK").ToString(), "True");
                // Controller remappers (from Nipeno's launcher 1.3.4, PR #2): a warning with advice, no fix; Steam alone is OK,
                // its line saying what to do if presses come twice.
                Func<SystemChecks.Facts, SystemChecks.Check> remappers = x => SystemChecks.Judge(x).Find(c => c.Name == "Controller remappers");
                f.Steam = true;
                int toFix = SystemChecks.Judge(f).FindAll(c => c.Level == SystemChecks.Warning || c.Level == SystemChecks.Problem).Count;
                Same("system: Steam alone", remappers(f).Level + " " + remappers(f).Value.Contains("Steam Input") + " " + (remappers(f).Why == null), "OK True True");
                f.Remappers = SystemChecks.RemappersIn(new string[] { "steam", "ds4windows", "reWASDEngine", "reWASDTray" });
                Same("system: a remapper", remappers(f).Level + " " + remappers(f).Value + " " + (remappers(f).Fix == null) + " " + remappers(f).Why.StartsWith("larp reads controllers itself"),
                    "Warning DS4Windows, reWASD running. True True");
                Same("system: a remapper is one more to fix", SystemChecks.Summary(SystemChecks.Judge(f)), (toFix + 1) + " to fix");
                // The parts read at once, each at most its time: a slow one is "Couldn't check", the rest judged; each part
                // told as it arrives, those still out "Checking…" (1.4 test: a busy PC took over 2 minutes).
                SystemChecks.Facts parts = new SystemChecks.Facts { Full = true, GameExe = game, Card = "AMD Radeon RX 7900 XTX" };
                List<string> told = new List<string>();
                string midway = null;
                List<SystemChecks.Step> steps = new List<SystemChecks.Step> {
                    new SystemChecks.Step { Name = "page file", Checks = new string[] { "Page file" }, Read = delegate(SystemChecks.Facts x) { System.Threading.Thread.Sleep(3000); x.PageAuto = true; } },
                    new SystemChecks.Step { Name = "free disk", Checks = new string[] { "Free disk" }, Read = delegate(SystemChecks.Facts x) { x.Free = new List<KeyValuePair<string, double>> { new KeyValuePair<string, double>("C:", 200) }; } },
                    new SystemChecks.Step { Name = "broken", Checks = new string[] { "Overlays" }, Read = delegate(SystemChecks.Facts x) { throw new InvalidOperationException("WMI"); } } };
                DateTime t0 = DateTime.UtcNow;
                SystemChecks.Run(steps, parts, 300, delegate(SystemChecks.Facts x) { lock (told) { told.Add("in"); if (midway == null) midway = SystemChecks.Judge(x).Find(c => c.Name == "Page file").Value; } });
                double waited = (DateTime.UtcNow - t0).TotalMilliseconds;
                List<SystemChecks.Check> judgedParts = SystemChecks.Judge(parts);
                SystemChecks.Check page = judgedParts.Find(c => c.Name == "Page file");
                Same("system: parts at once, a slow one not waited for", (waited < 2500) + " " + page.Level + " " + page.Value.StartsWith("Couldn't check") + " " + page.Value.Contains("page file") + " " + (page.Fix == null)
                    + " | " + judgedParts.Find(c => c.Name == "Free disk").Level + " " + parts.Took.ContainsKey("free disk") + " " + parts.Missed.Contains("page file") + " " + parts.Missed.Contains("broken")
                    + " | " + told.Count + " " + midway + " | " + SystemChecks.Summary(judgedParts),
                    "True Not known True True True | OK True True False | 2 Checking… | All good");
                Same("system: no game", judged(new SystemChecks.Facts { Card = "AMD Radeon RX 7900 XTX", GameExe = "" }), "Graphics driver:OK | Game files:Problem:game");
                Same("system: no card", judged(new SystemChecks.Facts { GameExe = game }), "Graphics driver:Problem | Game files:OK");
                // No replacement shaders is how a package is (native rules); an older version's files left in the folder are said.
                Same("system: no shader folder", judged(new SystemChecks.Facts { Card = "AMD Radeon RX 7900 XTX", GameExe = game, Larp = larp, ShaderFiles = -1 }).Contains("Replacement shaders").ToString(), "False");
                Same("system: old shader files", judged(new SystemChecks.Facts { Card = "AMD Radeon RX 7900 XTX", GameExe = game, Larp = larp, ShaderFiles = 306 }).Contains("Replacement shaders:Warning").ToString(), "True");
                // A card without the ray tracing larp needs is a Problem with its own line (GTX 1660 Ti report, 12-20: white picture).
                Same("system: a card without ray tracing", judged(new SystemChecks.Facts { Card = "NVIDIA GeForce GTX 1660 Ti", GameExe = game, Heap = "set" }), "Graphics driver:OK | Graphics card:Problem | Game files:OK | NVIDIA shader heap:OK");
                Same("system: no ray tracing says what it needs", SystemChecks.Judge(new SystemChecks.Facts { Card = "NVIDIA GeForce GTX 1660 Ti", GameExe = game, Heap = "set" }).Find(c => c.Name == "Graphics card").Why.Contains("RTX 20 series or newer").ToString(), "True");
                Same("system: no ray tracing is one to fix", SystemChecks.Summary(SystemChecks.Judge(new SystemChecks.Facts { Card = "NVIDIA GeForce GTX 1660 Ti", GameExe = game, Heap = "set" })), "1 to fix");
            }
            finally { Directory.Delete(root, true); }
            Func<string, string> rt = n => SystemChecks.NoRayTracing(n) == null ? "ok" : "no";
            Same("system: cards without ray tracing, by name", string.Join(" ", Array.ConvertAll(new string[] {
                    "NVIDIA GeForce GTX 1660 Ti", "NVIDIA GeForce GTX 1080 Ti", "NVIDIA GeForce GT 1030", "NVIDIA GeForce MX450", "AMD Radeon RX 5700 XT", "AMD Radeon(TM) RX 580",
                    "AMD Radeon RX Vega 64", "AMD Radeon VII", "AMD Radeon R9 390",
                    "NVIDIA GeForce RTX 2060", "NVIDIA GeForce RTX 5080", "NVIDIA RTX A4000", "AMD Radeon RX 6700 XT", "AMD Radeon RX 6500 XT", "AMD Radeon RX 7900 XTX", "AMD Radeon RX 9070 XT",
                    "Intel(R) Arc(TM) B580 Graphics", "AMD Radeon(TM) Graphics", "AMD Radeon Vega 8 Graphics", "Microsoft Basic Render Driver", "" }, n => rt(n))),
                "no no no no no no no no no ok ok ok ok ok ok ok ok ok ok ok ok");
            Same("system: NVIDIA's driver version", SystemChecks.DriverName("NVIDIA GeForce RTX 4070", "32.0.15.6614") + " " + SystemChecks.DriverName("NVIDIA GeForce RTX 5080", "32.0.16.2147") + " " + SystemChecks.DriverName("AMD Radeon", "31.0.24033.1003"),
                "566.14 621.47 31.0.24033.1003");
            Same("system: integrated", SystemChecks.Integrated("Intel(R) UHD Graphics 770") + " " + SystemChecks.Integrated("Intel(R) Arc(TM) A770 Graphics") + " " + SystemChecks.Integrated("AMD Radeon(TM) Graphics")
                + " " + SystemChecks.Integrated("AMD Radeon RX 7900 XTX") + " " + SystemChecks.Integrated("NVIDIA GeForce RTX 4070"), "True False True False False");
            // Discord and OBS by process no more (1.4 test: Discord's overlay was off): larp's log says when they hook the game.
            Same("system: overlays", string.Join(", ", SystemChecks.OverlaysIn(new string[] { "rtss", "RTSSHooksLoader64", "obs64", "Discord", "notepad" }).ToArray()), "RivaTuner Statistics Server");
            string hookLog = Path.Combine(Temp("hooks"), "larp-1.log");
            File.WriteAllText(hookLog, "x\n2026-12-12T09:00:00Z  WARN larp_gpu::hooks: overlay hooked into the game: Discord (DiscordHook64.dll): its in-game overlay is on\n"
                + "2026-12-12T09:00:00Z  WARN larp_gpu::hooks: overlay hooked into the game: Steam (GameOverlayRenderer64.dll): x\n");
            Same("system: overlays in the game", string.Join(", ", SystemChecks.Hooked(hookLog).ToArray()) + " | " + SystemChecks.Hooked(null).Count, "Discord, Steam | 0");
            Same("system: the run a log is of, from its name (#417)", SystemChecks.RunTime(@"C:\x\larp-20261214-182501.log") + "|" + SystemChecks.RunTime(hookLog) + "|" + SystemChecks.RunTime(null), "14 Dec 18:25||");
            Same("system: the overlay line names the run", SystemChecks.Judge(new SystemChecks.Facts { Card = "NVIDIA GeForce RTX 4070", Full = true, Hooked = new List<string> { "NVIDIA overlay" }, HookedRun = "14 Dec 18:25" }).Find(c => c.Name == "Overlays").Value,
                "In the last run's game (14 Dec 18:25): NVIDIA overlay.");
            Same("system: an overlay in the game warns", judged(new SystemChecks.Facts { Card = "NVIDIA GeForce RTX 4070", Full = true, Hooked = new List<string> { "Discord" } }).Contains("Overlays:Warning").ToString(), "True");
            Same("system: remappers", string.Join(", ", SystemChecks.RemappersIn(new string[] { "x360ce_x64", "DSX", "joytokey", "BetterJoyForCemu", "antimicrox", "XOutput", "InputMapper", "steam", "notepad" }).ToArray()),
                "DSX, x360ce, InputMapper, JoyToKey, BetterJoy, XOutput, AntiMicroX");
        }

        static void FinderTests()
        {
            string top = Temp("finder"), pkg = Path.Combine(top, "larp-dilih-1.4"), game = Path.Combine(top, "TheGame");
            try
            {
                Touch(Path.Combine(pkg, @"bin\larp.exe"), "", 0);
                Same("finder: nothing", GameFinder.Find(pkg) ?? "null", "null");
                Touch(Path.Combine(game, "game_scarlett_master.exe"), "", 0);
                Same("finder: no shaders.rpf, not the game", GameFinder.Find(pkg) ?? "null", "null");
                Touch(Path.Combine(game, "shaders.rpf"), "", 0);
                Same("finder: beside the package", Path.GetFileName(Path.GetDirectoryName(GameFinder.Find(pkg) ?? "x\\null")), "TheGame");
                string far = Path.Combine(Temp("finder-far"), "Elsewhere");
                Touch(Path.Combine(far, "game.exe"), "", 0);
                Touch(Path.Combine(far, "shaders.rpf"), "", 0);
                File.WriteAllText(Path.Combine(pkg, "game-dir.txt"), far + "\r\n");
                Same("finder: game-dir.txt first", GameFinder.Find(pkg), Path.Combine(far, "game.exe"));
                Directory.Delete(Path.GetDirectoryName(far), true);
                Same("finder: larp's own refused", (GameFinder.Refuse(Path.Combine(pkg, @"bin\larp.exe"), pkg) != null) + " " + (GameFinder.Refuse(@"X:\a\larp-launcher.exe", null) != null)
                    + " " + (GameFinder.Refuse(Path.Combine(pkg, @"bin\other.exe"), pkg) != null) + " " + (GameFinder.Refuse(Path.Combine(game, "game_scarlett_master.exe"), pkg) == null), "True True True True");
            }
            finally { Directory.Delete(top, true); }
        }

        static void ExitCodeTests(string repo)
        {
            Same("exit: device removed", ExitCodes.Explain(unchecked((int)0x887A0005), "").Code + " " + ExitCodes.Explain(unchecked((int)0x887A0005), "").What.StartsWith("The graphics card was reset"), "-2005270523 (0x887A0005) True");
            Same("exit: larp's error", ExitCodes.Explain(1, "no game_scarlett_master.exe").What, "larp stopped: no game_scarlett_master.exe");
            Same("exit: out of memory", ExitCodes.Explain(unchecked((int)0xC0000409), "memory allocation of 1024 bytes failed").What.StartsWith("Windows refused larp more memory").ToString(), "True");
            Same("exit: breakpoint", ExitCodes.Explain(-2147483645, "").Try.StartsWith("Turn frame generation off").ToString(), "True");
            Same("exit: unknown", ExitCodes.Explain(42, "").Code + " " + ExitCodes.Explain(42, "").Try.StartsWith("Save a bug report"), "42 True");
            string log = Path.Combine(Temp("exit"), "larp-1.log");
            File.WriteAllText(log, "line\nError: first\nmore\nError: last one\n");
            Same("exit: last error line", ExitCodes.LastError(log), "last one");
            Directory.Delete(Path.GetDirectoryName(log), true);

            // The crash advice (from Nipeno's launcher 1.3.4, PR #2): the device's reset with the NVIDIA shader heap unset
            // or set, out of memory by code or by larp's words, larp's panic, a DLL that did not load.
            Func<uint, string, string, bool, ExitCodes.Meaning> explain = (c, e, cr, heap) => ExitCodes.Explain(unchecked((int)c), e, cr, heap);
            ExitCodes.Meaning m = explain(0x887A0020, "", "", true);
            Same("exit: driver internal error, heap unset", m.What.StartsWith("The graphics card was reset") + " " + m.Tab + " " + (m.Page ?? "-") + " " + m.Try.Contains("NVIDIA shader heap"), "True System - True");
            m = explain(0x887A0006, "", "", false);
            Same("exit: device hung, heap set", m.Tab + " " + m.Page + " " + ExitCodes.ShowMe(m), "Settings Graphics Open Graphics");
            Same("exit: host GPU failure in crashes.log", explain(1, "", "larp: host GPU failure: device removed (0x887A0005)", false).What.StartsWith("The graphics card was reset").ToString(), "True");
            foreach (uint c in new uint[] { 0xC0000017, 0x8007000E, 1455, 0x800705AF })
                Same("exit: out of memory " + c.ToString("X"), explain(c, "", "", false).What.StartsWith("Windows refused larp more memory") + " " + explain(c, "", "", false).Tab, "True System");
            Same("exit: os error 1455 in the error", explain(1, "could not map the title: The paging file is too small for this operation to complete. (os error 1455)", "", false).Tab, "System");
            Same("exit: commit limit in crashes.log", explain(0xC0000005, "", "larp: Windows commit limit reached while committing 4096 bytes", false).What.StartsWith("Windows refused").ToString(), "True");
            m = explain(101, "", "", false);
            Same("exit: larp's panic", m.What.Contains("panic") + " " + (m.Tab ?? "-") + " " + (ExitCodes.ShowMe(m) ?? "-") + " " + m.Try.StartsWith("Save a bug report"), "True - - True");
            Same("exit: a panic in crashes.log", explain(0xC0000409, "", "larp: panic on thread \"main\": oops", false).What.Contains("panic").ToString(), "True");
            foreach (uint c in new uint[] { 0xC0000135, 0xC0000142, 0xC000007B })
                Same("exit: a DLL " + c.ToString("X"), explain(c, "", "", false).What.StartsWith("A program file") + " " + explain(c, "", "", false).Page, "True Game & Folders");
            Same("exit: closed from outside: nothing to show", ExitCodes.ShowMe(explain(0xC000013A, "", "", false)) == null ? "none" : "a button", "none");

            // Every Settings page an advice names (in its text or its Show me) is one the Settings tab has.
            string pages = Regex.Match(File.ReadAllText(Path.Combine(repo, @"launcher\PageSettings.cs")), "SettingsNames = \\{ (.*?) \\};").Groups[1].Value;
            Same("exit: the Settings pages read", pages.Contains("\"Graphics\"").ToString(), "True");
            uint[] all = { 1, 101, 1455, 0x80000003, 0x8007000E, 0x800705AF, 0x887A0005, 0x887A0006, 0x887A0007, 0x887A0020, 0xC0000005, 0xC000001D,
                0xC0000017, 0xC000007B, 0xC00000FD, 0xC0000135, 0xC0000142, 0xC000013A, 0xC0000374, 0xC0000409, 42 };
            foreach (uint c in all)
                foreach (bool heap in new bool[] { false, true })
                {
                    ExitCodes.Meaning e = explain(c, "", "", heap);
                    if (e.Page != null) Same("exit " + c.ToString("X") + ": Show me's page is a Settings page", (e.Tab == "Settings" && pages.Contains("\"" + e.Page + "\"")).ToString(), "True");
                    if (e.Tab != null) Same("exit " + c.ToString("X") + ": Show me's tab", (e.Tab == "Settings" || e.Tab == "System").ToString(), "True");
                    foreach (Match n in Regex.Matches(e.Try, @"Settings > ([^>.,()]+?)(?: >|[.,()]| and | to |$)"))
                        Same("exit " + c.ToString("X") + ": names a Settings page: " + n.Groups[1].Value, pages.Contains("\"" + n.Groups[1].Value.Trim() + "\"").ToString(), "True");
                    Same("exit " + c.ToString("X") + ": no Check this PC button", e.Try.Contains("Check this PC").ToString(), "False");
                }

            // The run's part of crashes.log: its process's reports from its start on (a minute's slack), every one of them.
            string crashes = "unix time 1000, process 7\nold run\nunix time 2000, process 9\nlarp: host GPU failure: x\nunix time 2001, process 8\nanother program\r\nunix time 2002, process 9\nlarp: panic on thread \"a\": y\n";
            Same("crash: this run's reports", ExitCodes.CrashSince(crashes, 1990, 9).Replace("\r", ""), "larp: host GPU failure: x\nlarp: panic on thread \"a\": y\n");
            Same("crash: any process", ExitCodes.CrashSince(crashes, 2000, 0).Contains("another program").ToString(), "True");
            Same("crash: none since the start", ExitCodes.CrashSince(crashes, 5000, 9), "");
            string none = Temp("crash");
            Same("crash: no file", ExitCodes.ReadCrash(Path.Combine(none, "crashes.log"), DateTime.Now, 1), "");
            Directory.Delete(none, true);
        }

        static void AddonTests()
        {
            string dir = Temp("addon");
            try
            {
                Touch(Path.Combine(dir, "vise_core.dll"), "core", 0);
                Touch(Path.Combine(dir, @"plugins\a.asi"), "a", 0);
                Touch(Path.Combine(dir, "vise.ini"), "mine", 0);
                Touch(Path.Combine(dir, @"scripts\s.luau"), "script", 0);
                string record = Path.Combine(dir, Addons.ViseRecord);
                int count;
                Same("addon: no record", Addons.Verify(record, dir, out count) ?? "null", "null");
                Addons.Write(record, dir, new string[] { "vise_core.dll", @"plugins\a.asi", "vise.ini", @"scripts\s.luau" });
                Same("addon: verified", Addons.Verify(record, dir, out count) + "|" + count, "|4");
                File.WriteAllText(Path.Combine(dir, @"plugins\a.asi"), "changed");
                Same("addon: changed", Addons.Verify(record, dir, out count), @"plugins\a.asi (changed)");
                List<string> left = Addons.Remove(record, dir, Addons.ViseKeeps);
                Same("addon: removed what was installed, kept the player's", string.Join(",", left.ToArray()) + " " + File.Exists(Path.Combine(dir, "vise_core.dll")) + " " + File.Exists(Path.Combine(dir, "vise.ini"))
                    + " " + File.Exists(Path.Combine(dir, @"scripts\s.luau")) + " " + File.Exists(Path.Combine(dir, @"plugins\a.asi")) + " " + File.Exists(record), @"plugins\a.asi False True True True False");
                Same("addon: no record, nothing deleted", Addons.Remove(record, dir, null) == null ? "null" : "list", "null");
            }
            finally { Directory.Delete(dir, true); }
        }

        static void Misc14Tests(Opt[] opts)
        {
            // Log: Minimal is the default and keeps the old "info" key (a saved log=info is minimal: nothing set);
            // Full sets LARP_LOG=full, Warnings only LARP_LOG=warn.
            Opt log = Array.Find(opts, o => o.Key == "log");
            Same("log: choices", log.Otherwise + " " + string.Join(",", log.Values) + " " + log.Names[0], "info info,full,warn Minimal");
            Func<string, string> logEnv = v => Array.Find(Env(Stored("log", v), opts).Split(' '), e => e.StartsWith("LARP_LOG=")) ?? "unset";
            Same("log: variables", logEnv("info") + " " + logEnv("full") + " " + logEnv("warn") + " " + (Array.Find(Env(new Store(), opts).Split(' '), e => e.StartsWith("LARP_LOG=")) ?? "unset"),
                "unset LARP_LOG=full LARP_LOG=warn unset");
            // Bring over: the whole cache (Nipeno's launcher 1.3.4 PR) but one run's measurement tables and a carry's own
            // leftovers; only the parts the user cache lacks.
            string cache = Temp("carrycache"), userCache = Temp("carryto");
            Touch(Path.Combine(cache, @"pipelines\blobs-10de-566\a"), "x", 0);
            Touch(Path.Combine(cache, @"pipelines\blobs\b"), "x", 0);
            Touch(Path.Combine(cache, @"pipelines\list.bin"), "x", 0);
            Touch(Path.Combine(cache, @"pipelines\created-1.bin"), "x", 0);
            Touch(Path.Combine(cache, @"pipelines\chunk-asks.tsv"), "x", 0);
            Touch(Path.Combine(cache, @"pipelines\blobs-1.before-carry-over-20261212-0101\c"), "x", 0);
            Touch(Path.Combine(cache, @"shaders\0123456789abcdef\aa\bb"), "x", 0);
            Touch(Path.Combine(cache, @"dstorage\d"), "x", 0);
            Touch(Path.Combine(cache, @"images\i"), "x", 0);
            Touch(Path.Combine(cache, @"new-part.bin"), "x", 0);
            Touch(Path.Combine(cache, @"x.carrying"), "x", 0);
            Same("carry: the cache's parts", string.Join(",", CarryOver.CacheParts(cache).ToArray()),
                @"dstorage,images,new-part.bin,pipelines\blobs,pipelines\blobs-10de-566,pipelines\created-1.bin,pipelines\list.bin,shaders\0123456789abcdef");
            Touch(Path.Combine(userCache, @"pipelines\blobs\z"), "mine", 0);
            Touch(Path.Combine(userCache, @"shaders\fedcba9876543210\x"), "mine", 0);
            Same("carry: only what the user cache lacks", string.Join(",", CarryOver.Missing(cache, userCache).ToArray()),
                @"dstorage,images,new-part.bin,pipelines\blobs-10de-566,pipelines\created-1.bin,pipelines\list.bin,shaders\0123456789abcdef");
            Directory.Delete(cache, true);
            Directory.Delete(userCache, true);
            // The key editor's situations, from a row's name.
            Same("keys: situations", KeyBindings.Situation("A") + " / " + KeyBindings.Situation("INPUT_RELOAD") + " / " + KeyBindings.Situation("INPUT_VEH_CAR_ATTACK") + " / " + KeyBindings.Situation("Axis INPUT_VEH_FLY_PITCH_UD")
                + " / " + KeyBindings.Situation("INPUT_VEH_PUSHBIKE_PEDAL") + " / " + KeyBindings.Situation("INPUT_PARACHUTE_DETACH") + " / " + KeyBindings.Situation("INPUT_FRONTEND_ACCEPT") + " / " + KeyBindings.Situation("INPUT_0xE0C80020"),
                "General (every situation) / On foot / Driving / Flying / Cycling / Parachute / Menus and map / Unnamed actions");
            Same("keys: every row has a situation", KeyBindings.Rows(KeyBindings.Default(false)).TrueForAll(r => Array.IndexOf(KeyBindings.Situations, KeyBindings.Situation(r[0])) >= 0).ToString(), "True");
            Same("keys: default keys", KeyBindings.DefaultKeys("INPUT_RELOAD", false), "R");
            // A key another row of the same situation has (Swap / Keep both / Cancel): only that situation's rows, the row
            // itself left out, keys compared without case or context.
            List<string[]> keyRows = KeyBindings.Rows("A = Space, Enter\r\nY = E\r\nB = C\r\nINPUT_RELOAD = R\r\nINPUT_COVER = q @ INPUT_AIM\r\nINPUT_VEH_HORN = E\r\nINPUT_JUMP = Space\r\n");
            Func<string, string[]> keyRow = n => keyRows.Find(r => r[0] == n);
            Func<List<string[]>, string> keyNames = l => string.Join(",", l.ConvertAll(r => r[0]).ToArray());
            Same("keys: in use in General", keyNames(KeyBindings.Meets(keyRows, keyRow("B"), "SPACE")), "A");
            Same("keys: in use on foot, with a context", keyNames(KeyBindings.Meets(keyRows, keyRow("INPUT_RELOAD"), "Q")), "INPUT_COVER");
            Same("keys: another situation's is no conflict", keyNames(KeyBindings.Meets(keyRows, keyRow("INPUT_RELOAD"), "E")), "");
            Same("keys: the row's own key is no conflict", keyNames(KeyBindings.Meets(keyRows, keyRow("A"), "Space")), "");
            Same("keys: swap, replaced", KeyBindings.GaveUp("Space, Enter", "space", "C"), "Enter, C");
            Same("keys: swap, added beside", KeyBindings.GaveUp("Space, Enter", "Space", null), "Enter");
            Same("keys: swap, the old keys not doubled", KeyBindings.GaveUp("Space @ INPUT_JUMP", "Space", "Space, C"), "C");
            Same("keys: swap, left with none", KeyBindings.GaveUp("q @ INPUT_AIM", "Q", null), "");
            // 1.4.1's shop lines (Tab and Q fired both shop steps in the wardrobe): no longer in the layout or the top-up,
            // and taken out of a file where the first top-up (on the player's LB / RB keys) or the layout wrote them.
            int shopN;
            Same("keys: no shop lines in the default layout", KeyBindings.Default(false).Contains("SHOP_MENU").ToString(), "False");
            Same("keys: the top-up adds no shop lines", KeyBindings.TopUp("LB = Tab\r\n", KeyBindings.TopUp141, out shopN).Contains("SHOP_MENU").ToString(), "False");
            Same("keys: shop lines as written, taken out", KeyBindings.DropShop141("LB = 1, Tab\r\nRB = Q\r\nINPUT_SHOP_MENU_LEFT = 1, Tab\r\nINPUT_SHOP_MENU_RIGHT = q\r\nINPUT_RELOAD = R\r\n", out shopN) + shopN,
                "LB = 1, Tab\r\nRB = Q\r\nINPUT_RELOAD = R\r\n2");
            Same("keys: the layout's own shop line, taken out", KeyBindings.DropShop141("LB = 1\nINPUT_SHOP_MENU_LEFT = Tab\n", out shopN) + shopN, "LB = 1\n1");
            string mine = "LB = Tab\r\nINPUT_SHOP_MENU_LEFT = Tab, 1\r\nINPUT_SHOP_MENU_RIGHT = none\r\n";
            Same("keys: shop lines the player changed, kept", KeyBindings.DropShop141(mine, out shopN) + shopN, mine + "0");
            Same("keys: a Classic file, kept", KeyBindings.DropShop141("# Scheme = classic\nINPUT_SHOP_MENU_LEFT = Tab\n", out shopN) + shopN, "# Scheme = classic\nINPUT_SHOP_MENU_LEFT = Tab\n0");
            Same("keys: the question", KeyBindings.InUse("Space", KeyBindings.Label("B", false), new List<string[]> { keyRow("A") }, false),
                "Space is already the key of A / Cross: jump, climb (car: handbrake) in this situation. Swap gives it the keys B / Circle: crouch (car: headlights) had instead; Keep both makes Space do both.");
            // Swap written through SetRow keeps the other row's context.
            Same("keys: swap keeps the context", KeyBindings.Rows(KeyBindings.SetRow("INPUT_COVER = q @ INPUT_AIM\r\n", "INPUT_COVER", KeyBindings.GaveUp("q @ INPUT_AIM", "Q", "R")))[0][1], "R @ INPUT_AIM");
            // The bug report has precompile.log (1.4).
            Directory.CreateDirectory(Store.LogDir);
            File.WriteAllText(Path.Combine(Store.LogDir, "precompile.log"), "precompile");
            Same("bug report: precompile.log", BugReport.Collect(new Store(), null, null).Exists(p => p.Key == "precompile.log").ToString(), "True");
            // The Console's filters and search.
            Same("console: filters", MainForm.LogLineShown("2026 WARN x", "Warnings", "") + " " + MainForm.LogLineShown("2026 INFO x", "Warnings", "") + " " + MainForm.LogLineShown("Error: x", "Errors", "")
                + " " + MainForm.LogLineShown("2026 WARN x", "Errors", "") + " " + MainForm.LogLineShown("2026 INFO shader", "All", "SHADER") + " " + MainForm.LogLineShown("2026 INFO x", "All", "shader"), "True False True False True False");
            // A pop-up's facts line.
            Same("pop-up: facts", new Question { Changes = "x", Admin = true, Restart = true, Undo = "the same setting, off" }.Facts(), "Admin: yes, Windows asks once  \u00b7  Restart: yes, of Windows  \u00b7  Undo: the same setting, off");
            Same("pop-up: facts, nothing changed", new Question { Undo = "u" }.Facts() + "|" + new Question { Changes = "a\n\nb" }.ChangeList().Count, "Undo: u|2");
            // A failed write is said (settings.ini read only).
            string ini = Path.Combine(Temp("ro"), "settings.ini");
            File.WriteAllText(ini, "[picture]\nfps = 60\n");
            File.SetAttributes(ini, FileAttributes.ReadOnly);
            string said = GameIni.Write(ini, new Dictionary<string, string> { { "frame_rate", "30" } });
            File.SetAttributes(ini, FileAttributes.Normal);
            Same("failed writes: said", (said != null) + " " + (GameIni.Write(ini, new Dictionary<string, string> { { "frame_rate", "30" } }) == null), "True True");
            Directory.Delete(Path.GetDirectoryName(ini), true);
            // The mouse wheel changes a value only with the focus.
            Same("wheel: focus only", Wheel.Takes(true) + " " + Wheel.Takes(false), "True False");
            // The card is looked up once a session.
            double a, b;
            string c1 = Machine.Card(out a), c2 = Machine.Card(out b);
            Same("card: once a session", (c1 == c2 && a == b).ToString(), "True");
        }
    }
}
