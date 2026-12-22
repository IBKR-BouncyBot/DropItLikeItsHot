// One rule for defaults (1.4, owner: "lean to game own; unlock except known-broken"): every row's default is the
// game's own for the console chosen (the row's Otherwise; the Ray tracing row's Auto runs each key's console default,
// the ray-tracing structures included: Series S Low, Series X High, owner 12-12). It replaces the Low / Medium / High end tiers, the Low-end button
// and the small-card question. A dot marks a row not at its default, each page has Reset page, and the one-time step
// of 1.4 turns the old launcher's 30 fps cap into 60, once, saying so; every other setting of the player's carries over.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Windows.Forms;

namespace Larp
{
    // One console-defaults preset (ConsolePresets.All): its button, its help, the launcher rows it sets and the
    // settings.ini keys it writes that have no row of their own ("default": the key's line taken out, which runs the
    // console's own or larp's default).
    sealed class ConsolePreset
    {
        public string Id, Label, Help;
        public string[][] Rows;   // { row key, value }
        public string[][] Ini;    // { settings.ini key, text }
    }

    // The console defaults (1.4, from Nipeno's launcher 1.3.4 PR, PR #2; owner 12-12: a "dilih" button, and PlayStation 5
    // and PS5 Pro buttons from a datamine of the console versions' settings). One table, the only place these values
    // are: the first start's question and Settings > Graphics > Console defaults... both offer every entry, the one
    // that matches the card picked first (Series S on a laptop GPU or a card under 9.5 GB, else Series X). Each sets
    // the Console, Texture detail and Ray tracing rows and the picture keys without a row (global illumination, soft
    // shadows; dilih also the structures and Reflex), so picking one after another leaves nothing of the first. The console
    // buttons write each console's own soft shadows (High on Series S, Series X and both PlayStations; RC6, owner 12-20:
    // "accurate to the notes", larp-research/fork-graphics-defaults.md): "default" ran larp's Low there, which only the
    // dilih button keeps (the benches' value). Nothing here is a value of a known issue
    // (RenderMarks.Known), nor one a player's run holds back (sun and lamp shadows stay Low); the launcher tests check
    // every value against larp-game's settings.rs.
    static class ConsolePresets
    {
        // launcher.ini (its 1.3 name): the preset's Id once one was used, "kept" when the player kept their own (Keep my
        // settings, the window closed, or settings from before). Set: the first start does not ask again.
        public const string Key = "tier_chosen";
        public const string Kept = "kept";

        // The help shared by the two PlayStation buttons (owner 12-12).
        public const string PlayStationHelp = "From a datamine of the console versions' settings. PS5 uses Series X's values; PS5 Pro raises global "
            + "illumination to High and the ray-tracing structures to Ultra, and ray-traces distant lights. PS5 Pro also ray-traces lamp shadows; "
            + "dilih-stable keeps them Low until #244 is fixed. It ray-traces the sun's shadows too, which dilih-stable keeps Low (above Low, hair "
            + "casts no shadow in the sun).";

        static string[] P(string k, string v) { return new string[] { k, v }; }

        public static readonly ConsolePreset[] All = {
            new ConsolePreset { Id = "series-s", Label = "Series S",
                Help = "The game's own settings for the Series S: its lighter settings and smaller texture budget, Low ray-tracing structures, High soft shadows. For laptops and cards under 9.5 GB; the System tab says whether a lower Texture detail helps this card.",
                Rows = new string[][] { P("console", "series-s"), P("textures", "full"), P("raytracing", "auto") },
                Ini = new string[][] { P("global_illumination_quality", "default"), P("shadow_soft_shadows", "high") } },
            new ConsolePreset { Id = "series-x", Label = "Series X",
                Help = "The game's own settings for the Series X: High ray-tracing structures, Medium global illumination, High soft shadows, full textures.",
                Rows = new string[][] { P("console", "series-x"), P("textures", "full"), P("raytracing", "auto") },
                Ini = new string[][] { P("global_illumination_quality", "default"), P("shadow_soft_shadows", "high") } },
            // dilih-stable's own: the settings the benches run (owner 12-13): the Series X's
            // settings with larp's Low soft shadows and the ray-tracing structures at Low, the game's own RT denoisers,
            // DLSS at Quality without sharpening or Ray Reconstruction, no frame generation. Pacing stays Off (the
            // player's default since 1.4.1; the benches' Cap is the harness's). Reflex is left at its default, which is off without
            // frame generation, as the benches run it, and on with it (DLSS frame generation goes through Reflex).
            // The tests check each row against its default, but Upscaler quality.
            new ConsolePreset { Id = "dilih", Label = "dilih",
                Help = "dilih: the settings dilih-stable is tested and tuned with on our PCs (Quality upscaling, Low soft shadows and ray-tracing structures).",
                Rows = new string[][] { P("console", "series-x"), P("textures", "full"), P("raytracing", "auto"),
                    P("pacing", "off"), P("upscaler_mode", "quality"), P("sharpening", "off"), P("rr", "off"), P("framegen", "off") },
                Ini = new string[][] { P("global_illumination_quality", "default"), P("shadow_soft_shadows", "low"), P("bvh_quality", "low"),
                    P("reflex", "default") } },
            new ConsolePreset { Id = "ps5", Label = "PlayStation 5", Help = PlayStationHelp,
                Rows = new string[][] { P("console", "series-x"), P("textures", "full"), P("raytracing", "auto") },
                Ini = new string[][] { P("global_illumination_quality", "default"), P("shadow_soft_shadows", "high") } },
            // Series X plus global illumination High, the structures Ultra and distant-light shadows on (the Ray tracing
            // row's Ultra: sun and lamp shadows Low, moving shadows on), soft shadows the console's High. Not raised: the
            // sun's and lamps' (Low in every preset; known issues above), textures (full is the top).
            new ConsolePreset { Id = "ps5pro", Label = "PS5 Pro", Help = PlayStationHelp,
                Rows = new string[][] { P("console", "series-x"), P("textures", "full"), P("raytracing", "ultra") },
                Ini = new string[][] { P("global_illumination_quality", "high"), P("shadow_soft_shadows", "high") } },
        };

        public static ConsolePreset Find(string id) { return Array.Find(All, p => p.Id == id); }

        public static bool Laptop(string card) { return card != null && card.IndexOf("Laptop", StringComparison.OrdinalIgnoreCase) >= 0; }

        // The console that matches the card (the PR's rule): a laptop GPU or a card under 9.5 GB (as Machine.Card reads
        // it: an 8 GB card reads 7.99) plays as the Series S; any other card, or none found, as the Series X.
        public static string ForCard(string card, double vram)
        {
            return card != null && (Laptop(card) || vram > 0 && vram < 9.5) ? "series-s" : "series-x";
        }

        // Preset `p`'s row values. Every preset is the console's exactly, whatever the card (`vram` is not used since 1.4,
        // owner 12-12: Series S's textures are no longer put down a level or two for the card; the System tab's Texture
        // detail check recommends that instead, SystemChecks.TextureAdvice).
        public static List<KeyValuePair<string, string>> Rows(ConsolePreset p, double vram)
        {
            List<KeyValuePair<string, string>> l = new List<KeyValuePair<string, string>>();
            foreach (string[] r in p.Rows) l.Add(new KeyValuePair<string, string>(r[0], r[1]));
            return l;
        }

        // The settings.ini keys preset `p` writes (null: the key's line taken out, "default").
        public static Dictionary<string, string> Ini(ConsolePreset p)
        {
            Dictionary<string, string> d = new Dictionary<string, string>();
            foreach (string[] k in p.Ini) d[k[0]] = k[1] == "default" ? null : k[1];
            return d;
        }

        // Sets preset `p`'s rows in `s` and its keys in settings.ini `ini` (null: none yet, rows only), and remembers it.
        // The status line's text. The caller saves, then pushes the rows to settings.ini.
        public static string Apply(Store s, ConsolePreset p, double vram, string ini)
        {
            foreach (KeyValuePair<string, string> r in Rows(p, vram)) s.Set(r.Key, r.Value);
            s.Set(Key, p.Id);
            string failed = ini == null ? null : GameIni.Write(ini, Ini(p));
            return failed != null ? "The game's settings.ini could not be written (" + ini + "): " + failed
                : "Console defaults: " + p.Label + ". Each setting can still be changed in the lists.";
        }

        // The preset whose rows and keys the settings are at now (null: none).
        public static ConsolePreset Current(Store s, Opt[] opts, double vram, string ini)
        {
            Dictionary<string, string> file = ini == null ? new Dictionary<string, string>() : GameIni.Read(ini);
            foreach (ConsolePreset p in All)
            {
                bool rows = Rows(p, vram).TrueForAll(r => Settings.Value(s, opts, r.Key) == r.Value);
                bool keys = Array.TrueForAll(p.Ini, k => (file.ContainsKey(k[0]) ? file[k[0]] : "default") == k[1]);
                if (rows && keys) return p;
            }
            return null;
        }

        // Whether the first start asks: nothing answered yet and nothing from before. A player who already used the
        // launcher (a launch recorded: synced or hw_signature, a game picked, a row of these stored) or whose game
        // settings.ini is there (`gameSettings`) keeps their settings: marked kept, without asking. Read before Pull and
        // Recommended.ApplyIfNew, which set synced and hw_signature themselves.
        public static bool FirstRun(Store s, bool gameSettings)
        {
            if (s.Get(Key, "").Length > 0) return false;
            bool before = gameSettings || s.Get("synced", "") == "1" || s.Has("hw_signature") || s.Has("game_exe")
                || Array.Exists(new string[] { "console", "textures", "upscaler", "upscaler_mode", "raytracing", "framegen" }, k => s.Has(k));
            if (!before) return true;
            s.Set(Key, Kept);
            return false;
        }
    }

    // The question: the console defaults, a button for each preset (the card's console first and picked), with Keep my
    // settings (Cancel when asked again from Settings). Hovering or focusing a button shows its help below.
    class DefaultsForm : QuietForm
    {
        public ConsolePreset Picked;
        readonly Label help;

        public DefaultsForm(string card, double vram, bool first, ConsolePreset now)
        {
            Text = first ? "dilih-stable: your settings" : "Console defaults";
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false; MinimizeBox = false; ShowInTaskbar = false;
            StartPosition = FormStartPosition.CenterParent;
            BackColor = Theme.Base;
            AutoScaleMode = AutoScaleMode.None;
            Icon mark = Theme.AppIcon();
            if (mark != null) Icon = mark;
            int pad = Theme.S(24), w = Theme.S(560), y = Theme.S(18);
            Label head = Theme.Label("Console defaults", Theme.Brand, Theme.Text);
            head.Location = new Point(pad, y);
            y += head.PreferredHeight + Theme.S(10);
            string pc = card == null ? "no card found" : vram > 0 ? string.Format("{0} ({1:0} GB)", card, vram) : card;
            // dilih is the default served (owner 12-12): the button picked by Enter; the card's console is said as a fact.
            ConsolePreset match = ConsolePresets.Find("dilih"), forCard = ConsolePresets.Find(ConsolePresets.ForCard(card, vram));
            Label body = Theme.Label("This PC: " + pc + ". The default is dilih (the settings dilih-stable is tested with); this card matches the "
                + forCard.Label + (now != null ? ". Set now: " + now.Label : "") + ".\n"
                + "The game runs as on that console; everything else stays as it is. Each setting can still be changed in the lists, "
                + "and this again on Settings > Graphics.", Theme.Body, Theme.Dim);
            body.MaximumSize = new Size(w, 0);
            body.Location = new Point(pad, y);
            y += body.PreferredSize.Height + Theme.S(14);
            int x = pad, bh = Math.Max(Theme.S(34), Theme.Body.Height + Theme.S(16));
            List<Button> buttons = new List<Button>();
            help = Theme.Label(match.Help, Theme.Small, Theme.Text);
            foreach (ConsolePreset p in ConsolePresets.All)
            {
                ConsolePreset at = p;
                Button b = Theme.Button(p.Label, p == match ? ButtonKind.Primary : ButtonKind.Secondary);
                b.AccessibleDescription = p.Help;
                int bw = Math.Max(Theme.S(90), TextRenderer.MeasureText(p.Label, b.Font).Width + Theme.S(32));
                if (x + bw > pad + w) { x = pad; y += bh + Theme.S(8); }
                b.SetBounds(x, y, bw, bh);
                x += bw + Theme.S(8);
                EventHandler say = delegate { help.Text = at.Help; };
                b.MouseEnter += say;
                b.Enter += say;
                b.Click += delegate { Picked = at; Close(); };
                buttons.Add(b);
                if (p == match) AcceptButton = b;
            }
            y += bh + Theme.S(12);
            help.MaximumSize = new Size(w, 0);
            help.AutoSize = false;
            int helpH = 0;
            foreach (ConsolePreset p in ConsolePresets.All)
                helpH = Math.Max(helpH, TextRenderer.MeasureText(p.Help, help.Font, new Size(w, 0), TextFormatFlags.WordBreak).Height);
            help.SetBounds(pad, y, w, helpH + Theme.S(4));
            y += help.Height + Theme.S(14);
            Button keep = Theme.Button(first ? "Keep my settings" : "Cancel", ButtonKind.Secondary);
            int kw = Math.Max(Theme.S(96), TextRenderer.MeasureText(keep.Text, keep.Font).Width + Theme.S(40));
            keep.SetBounds(pad + w - kw, y, kw, bh);
            keep.Click += delegate { Picked = null; Close(); };
            y += bh + Theme.S(16);
            Controls.AddRange(new Control[] { head, body, help, keep });
            foreach (Button b in buttons) Controls.Add(b);
            CancelButton = keep;
            ClientSize = new Size(w + 2 * pad, y);
            ActiveControl = (Control)AcceptButton;
        }

        protected override void OnHandleCreated(EventArgs e) { base.OnHandleCreated(e); Theme.DarkFrame(Handle); }
    }

    static class Defaults
    {
        // Row `o`'s default with the store `s` as it is (the console chosen): the game's own for that console.
        // shortcut: no row's default differs between Series S and Series X here (the Ray tracing row's Auto leaves that to
        // larp, which runs each console's own); when one does, it goes here.
        public static string Of(Opt o, Store s) { return o.Otherwise; }

        // Whether row `o` is not at its default (its dot).
        public static bool Moved(Opt o, Store s)
        {
            return o.Of(s) != Of(o, s);
        }

        // Reset page: each of `rows` that is shown and can be changed put to its default. The labels of those that
        // changed, in order (empty: all were at their default). The caller saves and writes settings.ini.
        public static List<string> ResetPage(Store s, IEnumerable<Opt> rows)
        {
            List<string> changed = new List<string>();
            foreach (Opt o in rows)
            {
                if (o.Disabled != null || !Settings.ShownIn(o, s)) continue;
                if (!Moved(o, s)) continue;
                s.Set(o.Key, Of(o, s));
                changed.Add(o.Label);
            }
            return changed;
        }

        // ---- the one-time reset of 1.4 ----

        // launcher.ini: "done" once the reset ran (whatever it changed); the note it left on the Play page until the
        // player closes it.
        public const string Key = "reset_14", NoteKey = "reset_14_note";

        // Once: the old launcher's 30 fps cap becomes 60 (owner 12-12: "cap auto to 60"). Nothing else is touched: an
        // upgrade keeps the player's settings (owner 12-12: 1.4 keeps 1.3.2's; the upscaler quality, texture detail and
        // Further switches, DEV=1 too, stay as they were). Returns what it changed, a line ("Frame rate cap: 30 fps ->
        // 60 fps"), and keeps it as the Play page's note; an empty list when nothing needed changing or it ran before.
        // The caller saves and writes settings.ini.
        public static List<string> ResetOnce(Store s, Opt[] opts)
        {
            List<string> said = new List<string>();
            if (s.Get(Key, "") == "done") return said;
            foreach (string[] k in new string[][] { new string[] { "fps", "30" } })
            {
                Opt o = Array.Find(opts, x => x.Key == k[0]);
                if (o == null) continue;
                string now = o.Of(s), to = Of(o, s);
                if (now == to || (k[1] != null && now != k[1])) continue;
                string[] names = o.NamesFor != null ? o.NamesFor(s) : o.Names;
                said.Add(o.Label + ": " + Short(names[Array.IndexOf(o.Values, now)]) + " → " + Short(names[Array.IndexOf(o.Values, to)]));
                s.Set(o.Key, to);
            }
            s.Set(Key, "done");
            if (said.Count > 0) s.Set(NoteKey, string.Join("\n", said.ToArray()));
            return said;
        }

        // A value's name without its figures ("Performance 50% · 1280x720" -> "Performance").
        static string Short(string name)
        {
            int dot = name.IndexOf(" · ", StringComparison.Ordinal);
            name = dot < 0 ? name : name.Substring(0, dot);
            int pct = name.LastIndexOf(' ');
            return pct > 0 && name.EndsWith("%") ? name.Substring(0, pct) : name;
        }

        // The note on the Play page ("" when there is none or it was closed).
        public static string Note(Store s) { return s.Get(NoteKey, ""); }
        public static void CloseNote(Store s) { s.Set(NoteKey, ""); s.Save(); }
    }

    // Why a row does nothing with the other rows as they are (Opt.Idle): one rule each, a short reason.
    static class Idle
    {
        static string V(Store s, Opt[] opts, string key) { return Settings.Value(s, opts, key); }

        public static Func<Store, string> NeedsDlss(Opt[] opts)
        {
            return s => V(s, opts, "upscaler") == "dlss" ? null : "it works with NVIDIA DLSS only, and the Upscaler is " + Name(opts, s, "upscaler") + ".";
        }

        public static Func<Store, string> NeedsRr(Opt[] opts)
        {
            return s => V(s, opts, "upscaler") != "dlss" ? "it works with NVIDIA DLSS only, and the Upscaler is " + Name(opts, s, "upscaler") + "."
                : V(s, opts, "rr") != "on" ? "Ray Reconstruction is off." : null;
        }

        public static Func<Store, string> NeedsUpscaler(Opt[] opts)
        {
            return s => V(s, opts, "upscaler") == "off" ? "the Upscaler is Off: Render scale (upscaler off) sets the size instead." : null;
        }

        public static Func<Store, string> NeedsUpscalerOff(Opt[] opts)
        {
            return s => V(s, opts, "upscaler") != "off" ? "the Upscaler is " + Name(opts, s, "upscaler") + ": Upscaler quality sets the size instead." : null;
        }

        public static Func<Store, string> NeedsHdr(Opt[] opts)
        {
            return s => V(s, opts, "hdr") == "on" ? null : "HDR is off.";
        }

        public static Func<Store, string> NeedsWide(Opt[] opts)
        {
            return s => Settings.Shape(Settings.Resolved(V(s, opts, "resolution"))) == null ? "the Resolution is 16:9: the HUD fills the screen as it is." : null;
        }

        public static Func<Store, string> NeedsFrameGen(Opt[] opts)
        {
            return s => V(s, opts, "framegen") == "off" ? "Frame generation is off." : null;
        }

        public static Func<Store, string> NeedsDlssFrameGen(Opt[] opts)
        {
            return s => V(s, opts, "framegen") == "off" ? "Frame generation is off."
                : V(s, opts, "framegen_by") != "dlss" ? "the Frame generator is " + Name(opts, s, "framegen_by") + ": the backend is for the DLSS generator." : null;
        }

        public static Func<Store, string> NeedsCap(Opt[] opts)
        {
            return s => Array.Exists(opts, o => o.Key == "pacing") && V(s, opts, "pacing") == "off" ? Settings.FpsNeedsCap : null;
        }

        public static Func<Store, string> NeedsMouse(Opt[] opts)
        {
            return s => V(s, opts, "mnk") == "off" ? "Mouse and keyboard is off." : null;
        }

        // A row's value's name, without its figures.
        static string Name(Opt[] opts, Store s, string key)
        {
            Opt o = Array.Find(opts, x => x.Key == key);
            int at = Array.IndexOf(o.Values, o.Of(s));
            string n = at < 0 ? o.Of(s) : o.Names[at];
            int dot = n.IndexOf(" · ", StringComparison.Ordinal);
            return dot < 0 ? n : n.Substring(0, dot);
        }
    }
}
