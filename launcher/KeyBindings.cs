using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Text;
using System.Windows.Forms;

namespace Larp
{
    // Mouse and keyboard as larp-frontier has it (cuddlyblanket/larp-frontier's launcher Controls tab, ported from its
    // PowerShell to this launcher): one bindings.ini, beside larp.exe, that the game reads at its start (native mouse
    // and keyboard: the game's own controls read the keys, after Night6767's native-truekeys). Its controller rows bind
    // keys to a pad button, its INPUT_ rows to one of the game's actions by name; lines this launcher does not show are
    // kept as written. The default and Classic layouts are built in (crates\larp-hle\src\modules\gameinput\bindings.txt
    // and bindings-classic.txt, larp-frontier's presets\default.ini and classic.ini).
    static class KeyBindings
    {
        static string Resource(string name)
        {
            using (Stream s = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
            {
                if (s == null) return "";
                using (StreamReader r = new StreamReader(s, Encoding.UTF8)) return r.ReadToEnd();
            }
        }

        // The built-in layout for the game's Default control scheme, or its Classic one.
        public static string Default(bool classic) { return Resource(classic ? "bindings-classic.txt" : "bindings.txt"); }

        // The bindings.ini larp reads by default: beside larp.exe.
        public static string PathFor(string larp) { return Path.Combine(Path.GetDirectoryName(larp), "bindings.ini"); }

        // `path` made from the built-in default layout when there is none. True if it was made.
        public static bool Ensure(string path)
        {
            if (File.Exists(path)) return false;
            string text = Default(false);
            if (text.Length == 0) return false;
            File.WriteAllText(path, text.Replace("\r\n", "\n").Replace("\n", "\r\n"), new UTF8Encoding(false));
            return true;
        }

        // 1.4.1's keyboard fixes (and the hot-wire ring's arrows, which files from before 1.4 lack): the default
        // layout's lines of these names, added to a file of the Default scheme that has no line of that name.
        public static readonly string[] TopUp141 = {
            "INPUT_VEH_CAR_BOOST", "INPUT_GAME_MENU_TAB_LEFT", "INPUT_GAME_MENU_TAB_RIGHT", "INPUT_FRONTEND_LB", "INPUT_FRONTEND_RB",
            "INPUT_SCRIPT_PAD_UP", "INPUT_SCRIPT_PAD_DOWN", "INPUT_SCRIPT_PAD_LEFT",
            "INPUT_SCRIPT_PAD_RIGHT", "INPUT_MINIGAME_MOVE_PAD_UP", "INPUT_MINIGAME_MOVE_PAD_DOWN", "INPUT_MINIGAME_MOVE_PAD_LEFT",
            "INPUT_MINIGAME_MOVE_PAD_RIGHT", "Axis INPUT_0xBD2044F6", "Axis INPUT_0x1AAAE62A", "Axis INPUT_LOCKPICK_SINGLE_STICK_LR",
            "Axis INPUT_LOCKPICK_SINGLE_STICK_UD" };

        // A line's name (left of "="), spaces made single, or null for a line that binds nothing.
        static string LineName(string line)
        {
            string t = line.Split('#')[0].Trim();
            int eq = t.IndexOf('=');
            if (eq <= 0) return null;
            return string.Join(" ", t.Substring(0, eq).Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries));
        }

        // `text` with the default layout's lines named in `names` added at its end where it has no line of that name
        // (a player's own keys, "none" too, stay as written); a Classic file is left as it is. `added` counts them.
        public static string TopUp(string text, string[] names, out int added)
        {
            added = 0;
            if (Classic(text)) return text;
            HashSet<string> have = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (string line in text.Replace("\r\n", "\n").Split('\n')) { string n = LineName(line); if (n != null) have.Add(n); }
            Dictionary<string, string> pad = PadKeys(text);
            List<string> add = new List<string>();
            foreach (string line in Default(false).Replace("\r\n", "\n").Split('\n'))
            {
                string n = LineName(line);
                if (n == null || have.Contains(n) || !Array.Exists(names, x => x.Equals(n, StringComparison.OrdinalIgnoreCase))) continue;
                add.Add(WithPlayersKeys(line.Split('#')[0].Trim(), n, pad));
                have.Add(n);
            }
            if (add.Count == 0) return text;
            added = add.Count;
            string nl = text.Contains("\r\n") || !text.Contains("\n") ? "\r\n" : "\n";
            string body = text.Length == 0 || text.EndsWith("\n") ? text : text + nl;
            return body + "# Added by 1.4.1 (outfit tabs, nitrous held, car minigames' arrow keys); your own lines are kept." + nl + string.Join(nl, add.ToArray()) + nl;
        }

        // The keys of the player's controller-button lines (LB = Q, DpadDown = Down, ...), by button name.
        static Dictionary<string, string> PadKeys(string text)
        {
            Dictionary<string, string> keys = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (string line in text.Replace("\r\n", "\n").Split('\n'))
            {
                string n = LineName(line);
                if (n == null) continue;
                string t = line.Split('#')[0];
                string v = t.Substring(t.IndexOf('=') + 1).Trim();
                if (v.Length > 0 && !v.Equals("none", StringComparison.OrdinalIgnoreCase)) keys[n] = v;
            }
            return keys;
        }

        // The controller button whose keys a 1.4.1 line takes: the wardrobe and shop tabs follow LB/RB, nitrous LS,
        // the minigames' pad lines the d-pad, so a player who moved those buttons gets the lines on their own keys (the
        // shop lines: as the first 1.4.1 top-up wrote them, for DropShop141).
        static string ButtonOf(string name)
        {
            string u = name.ToUpperInvariant();
            if (u.EndsWith("TAB_LEFT") || u.EndsWith("FRONTEND_LB") || u.EndsWith("SHOP_MENU_LEFT")) return "LB";
            if (u.EndsWith("TAB_RIGHT") || u.EndsWith("FRONTEND_RB") || u.EndsWith("SHOP_MENU_RIGHT")) return "RB";
            if (u.EndsWith("VEH_CAR_BOOST")) return "LS";
            if (u.EndsWith("PAD_UP")) return "DpadUp";
            if (u.EndsWith("PAD_DOWN")) return "DpadDown";
            if (u.EndsWith("PAD_LEFT")) return "DpadLeft";
            if (u.EndsWith("PAD_RIGHT")) return "DpadRight";
            return null;
        }

        static string FirstKey(string keys) { return keys.Split(',')[0].Trim(); }

        // The default `line` (named `name`) on the player's keys for its button, where the player has that button's
        // line; else the default line as it is. "none" and a trailing Mouse are kept.
        static string WithPlayersKeys(string line, string name, Dictionary<string, string> pad)
        {
            int eq = line.IndexOf('=');
            string left = line.Substring(0, eq).TrimEnd(), right = line.Substring(eq + 1).Trim();
            List<string> parts = new List<string>(right.Split(',')); for (int i = 0; i < parts.Count; i++) parts[i] = parts[i].Trim();
            if (name.StartsWith("Axis ", StringComparison.OrdinalIgnoreCase))
            {
                // plus key, minus key[, Mouse]: Right/Left or Down/Up on the player's d-pad keys
                string[][] pairs = { new[] { "Right", "DpadRight" }, new[] { "Left", "DpadLeft" }, new[] { "Down", "DpadDown" }, new[] { "Up", "DpadUp" } };
                for (int i = 0; i < parts.Count && i < 2; i++)
                    foreach (string[] pr in pairs)
                        if (parts[i].Equals(pr[0], StringComparison.OrdinalIgnoreCase) && pad.ContainsKey(pr[1])) { parts[i] = FirstKey(pad[pr[1]]); break; }
                return left + " = " + string.Join(", ", parts.ToArray());
            }
            string button = ButtonOf(name);
            if (button == null || !pad.ContainsKey(button)) return line;
            bool none = parts.Count > 0 && parts[0].Equals("none", StringComparison.OrdinalIgnoreCase);
            return left + " = " + (none ? "none, " : "") + pad[button];
        }

        // The first 1.4.1 top-up's shop lines, as it wrote them (on the player's LB / RB keys): Tab and Q then fired
        // both of the shop's d-pad steps at once in the wardrobe. Taken out again; a line the player changed is kept.
        static readonly string[] Shop141 = { "INPUT_SHOP_MENU_LEFT = Tab", "INPUT_SHOP_MENU_RIGHT = Q" };

        // `text` without the lines of Shop141 still as the default layout or the top-up wrote them; a Classic file is
        // left as it is. `dropped` counts them.
        public static string DropShop141(string text, out int dropped)
        {
            dropped = 0;
            if (Classic(text)) return text;
            Dictionary<string, string> pad = PadKeys(text);
            List<string> keep = new List<string>();
            foreach (string line in text.Replace("\r\n", "\n").Split('\n'))
            {
                string n = LineName(line);
                string was = n == null ? null : Array.Find(Shop141, s => LineName(s).Equals(n, StringComparison.OrdinalIgnoreCase));
                if (was != null && (SameKeys(line, was) || SameKeys(line, WithPlayersKeys(was, n, pad)))) { dropped++; continue; }
                keep.Add(line);
            }
            if (dropped == 0) return text;
            string nl = text.Contains("\r\n") ? "\r\n" : "\n";
            return string.Join(nl, keep.ToArray());
        }

        // Whether two lines bind the same keys (spaces and case aside).
        static bool SameKeys(string a, string b)
        {
            Func<string, string> keys = l => { string t = l.Split('#')[0]; return string.Join(",", Array.ConvertAll(t.Substring(t.IndexOf('=') + 1).Split(','), k => k.Trim().ToUpperInvariant())); };
            return keys(a) == keys(b);
        }

        // DropShop141 on the file at `path`, written only when something is taken out. The number of lines taken out.
        public static int DropShop141File(string path)
        {
            if (!File.Exists(path)) return 0;
            int dropped;
            string text = DropShop141(File.ReadAllText(path), out dropped);
            if (dropped > 0) File.WriteAllText(path, text, new UTF8Encoding(false));
            return dropped;
        }

        // TopUp on the file at `path`, written only when something is added. The number of lines added.
        public static int TopUpFile(string path, string[] names)
        {
            if (!File.Exists(path)) return 0;
            int added;
            string text = TopUp(File.ReadAllText(path), names, out added);
            if (added > 0) File.WriteAllText(path, text, new UTF8Encoding(false));
            return added;
        }

        // `path` set to a built-in layout; a file that differs is kept as bindings.ini.bak. True if one was kept.
        public static bool Reset(string path, bool classic)
        {
            string text = Default(classic).Replace("\r\n", "\n").Replace("\n", "\r\n");
            bool kept = false;
            if (File.Exists(path))
            {
                string was = File.ReadAllText(path);
                if (was.Replace("\r\n", "\n") == text.Replace("\r\n", "\n")) return false;
                File.Copy(path, path + ".bak", true);
                kept = true;
            }
            File.WriteAllText(path, text, new UTF8Encoding(false));
            return kept;
        }

        // The control scheme a file is written for: "# Scheme = classic" at its top, else the default.
        public static bool Classic(string text)
        {
            foreach (string line in text.Replace("\r\n", "\n").Split('\n'))
            {
                string t = line.Trim().TrimStart('#').Trim();
                int eq = t.IndexOf('=');
                if (eq > 0 && t.Substring(0, eq).Trim().Equals("Scheme", StringComparison.OrdinalIgnoreCase))
                    return t.Substring(eq + 1).Trim().Equals("classic", StringComparison.OrdinalIgnoreCase);
            }
            return false;
        }

        // Lines of the file that are settings, not bindings (larp-frontier's settings/binds.rs NOT_BINDINGS).
        static readonly string[] NotBindings = {
            "Sensitivity", "InvertY", "NativeAim", "MenuMouse", "Scheme", "VehicleKeys", "StickMouseBoth", "AimSensitivity", "SprintMode", "Sprint",
            "TurnCap", "MousePointing", "AimedSensitivity", "Acceleration" };

        // What each controller row does in the game's Default control scheme (on foot; in a vehicle after "car:"),
        // as larp-frontier's launcher and F10 Bindings page name them.
        static readonly string[,] PadNames = {
            { "MoveUp", "Move forward (car: steer)" }, { "MoveDown", "Move back (car: steer)" }, { "MoveLeft", "Move left (car: steer)" },
            { "MoveRight", "Move right (car: steer)" }, { "A", "A / Cross: jump, climb (car: handbrake)" }, { "B", "B / Circle: crouch (car: headlights)" },
            { "X", "X / Square: melee" }, { "Y", "Y / Triangle: interact, enter (car: exit)" }, { "RT", "RT / R2: shoot (car: accelerate)" },
            { "LT", "LT / L2: aim (car: brake, reverse)" }, { "RB", "RB / R1: cover (car: shoot)" }, { "LB", "LB / L1: weapon wheel, holster (car: aim)" },
            { "LS", "LS click: run, twice: sprint (car: horn)" }, { "RS", "RS click: look behind" }, { "View", "View / Touchpad: map" },
            { "Menu", "Menu / Options: pause" }, { "DpadUp", "D-pad up: phone" }, { "DpadDown", "D-pad down: objective, minimap" },
            { "DpadLeft", "D-pad left: radio (car: left signal)" }, { "DpadRight", "D-pad right: detonate (car: right signal)" },
            { "LookUp", "Right stick up (camera; hijacking)" }, { "LookDown", "Right stick down (camera; hijacking)" },
            { "LookLeft", "Right stick left (camera; hijacking)" }, { "LookRight", "Right stick right (camera; hijacking)" } };
        static readonly string[,] ClassicNames = {
            { "A", "A / Cross: run, sprint (car: handbrake)" }, { "X", "X / Square: jump, climb" }, { "B", "B / Circle: melee (car: headlights)" },
            { "LS", "LS click: crouch (car: horn)" } };

        // A row's label: the controller row's job, else the action's name in words.
        public static string Label(string key, bool classic)
        {
            if (classic) for (int i = 0; i < ClassicNames.GetLength(0); i++) if (ClassicNames[i, 0].Equals(key, StringComparison.OrdinalIgnoreCase)) return ClassicNames[i, 1];
            for (int i = 0; i < PadNames.GetLength(0); i++) if (PadNames[i, 0].Equals(key, StringComparison.OrdinalIgnoreCase)) return PadNames[i, 1];
            string bare = key.StartsWith("Axis ", StringComparison.OrdinalIgnoreCase) ? key.Substring(5).Trim() + " (axis)" : key;
            if (bare.StartsWith("INPUT_", StringComparison.Ordinal)) bare = bare.Substring(6);
            if (bare.StartsWith("0x", StringComparison.OrdinalIgnoreCase)) return "Unnamed action " + bare;
            string prefix = "";
            if (bare.StartsWith("VEH_", StringComparison.Ordinal)) { prefix = "Vehicle: "; bare = bare.Substring(4); }
            string words = bare.ToLowerInvariant().Replace('_', ' ');
            return prefix + (words.Length > 0 ? char.ToUpperInvariant(words[0]) + words.Substring(1) : words);
        }

        // The rows the editor shows: every `name = keys` line that binds (the settings and Alias lines left out), in the
        // file's order. Each is { name, keys as written (with any "@ INPUT_X" context) }.
        public static List<string[]> Rows(string text)
        {
            List<string[]> rows = new List<string[]>();
            foreach (string line in text.Replace("\r\n", "\n").Split('\n'))
            {
                string t = line.Split('#')[0].Trim();
                int eq = t.IndexOf('=');
                if (eq <= 0) continue;
                string k = t.Substring(0, eq).Trim(), v = t.Substring(eq + 1).Trim();
                if (k.StartsWith("Alias ", StringComparison.OrdinalIgnoreCase)) continue;
                if (Array.Exists(NotBindings, n => n.Equals(k, StringComparison.OrdinalIgnoreCase))) continue;
                rows.Add(new string[] { k, v });
            }
            return rows;
        }

        // `text` with row `name`'s keys set to `keys` (its first line of that name; a comment after it and the
        // "@ INPUT_X" context kept), or the line added at the end when there is none.
        public static string SetRow(string text, string name, string keys)
        {
            string nl = text.Contains("\r\n") ? "\r\n" : "\n";
            List<string> lines = new List<string>(text.Replace("\r\n", "\n").Split('\n'));
            for (int i = 0; i < lines.Count; i++)
            {
                string body = lines[i], comment = "";
                int hash = body.IndexOf('#');
                if (hash >= 0) { comment = " " + body.Substring(hash); body = body.Substring(0, hash); }
                int eq = body.IndexOf('=');
                if (eq <= 0 || !body.Substring(0, eq).Trim().Equals(name, StringComparison.OrdinalIgnoreCase)) continue;
                string was = body.Substring(eq + 1);
                int at = was.IndexOf('@');
                string context = at >= 0 && keys.IndexOf('@') < 0 ? " @ " + was.Substring(at + 1).Trim() : "";
                lines[i] = body.Substring(0, eq).TrimEnd() + " = " + keys + context + (comment.Length > 0 ? comment : "");
                return string.Join(nl, lines.ToArray());
            }
            if (lines.Count > 0 && lines[lines.Count - 1].Length == 0) lines.Insert(lines.Count - 1, name + " = " + keys);
            else lines.Add(name + " = " + keys);
            return string.Join(nl, lines.ToArray());
        }

        // A key of the keyboard (its Windows virtual key) as bindings.ini names it (larp-frontier's Get-KeyName).
        public static string KeyName(int vk)
        {
            if ((vk >= 0x41 && vk <= 0x5A) || (vk >= 0x30 && vk <= 0x39)) return ((char)vk).ToString();
            if (vk >= 0x60 && vk <= 0x69) return "Num" + (vk - 0x60);
            if (vk >= 0x70 && vk <= 0x87) return "F" + (vk - 0x6F);
            switch (vk)
            {
                case 0x08: return "Backspace";
                case 0x09: return "Tab";
                case 0x0D: return "Enter";
                case 0x10: case 0xA0: case 0xA1: return "Shift";
                case 0x11: case 0xA2: case 0xA3: return "Ctrl";
                case 0x12: case 0xA4: case 0xA5: return "Alt";
                case 0x14: return "Caps";
                case 0x1B: return "Esc";
                case 0x20: return "Space";
                case 0x21: return "PgUp";
                case 0x22: return "PgDn";
                case 0x23: return "End";
                case 0x24: return "Home";
                case 0x25: return "Left";
                case 0x26: return "Up";
                case 0x27: return "Right";
                case 0x28: return "Down";
                case 0x2D: return "Ins";
                case 0x2E: return "Del";
            }
            return "0x" + vk.ToString("X2");
        }

        // A mouse button as bindings.ini names it.
        public static string ButtonName(MouseButtons b)
        {
            switch (b)
            {
                case MouseButtons.Left: return "Mouse1";
                case MouseButtons.Right: return "Mouse2";
                case MouseButtons.Middle: return "Mouse3";
                case MouseButtons.XButton1: return "Mouse4";
                case MouseButtons.XButton2: return "Mouse5";
            }
            return null;
        }

        // `keys` (a row's value) with `name` added, or `name` alone when `add` is false. Its context stays out of it.
        public static string Recorded(string keys, string name, bool add)
        {
            if (!add) return name;
            List<string> have = new List<string>();
            foreach (string k in keys.Split('@')[0].Split(','))
                if (k.Trim().Length > 0) have.Add(k.Trim());
            if (!have.Exists(k => k.Equals(name, StringComparison.OrdinalIgnoreCase))) have.Add(name);
            return string.Join(", ", have.ToArray());
        }

        // A row's keys without its context, one name each.
        static List<string> KeysOf(string keys)
        {
            List<string> have = new List<string>();
            foreach (string k in (keys ?? "").Split('@')[0].Split(','))
                if (k.Trim().Length > 0) have.Add(k.Trim());
            return have;
        }

        // The other rows of `row`'s situation that have `name` among their keys (1.4, as Nipeno's launcher 1.3.4 asked,
        // PR #2): a key given to one of them is asked about first, Swap, Keep both or Cancel.
        public static List<string[]> Meets(List<string[]> rows, string[] row, string name)
        {
            string at = Situation(row[0]);
            return rows.FindAll(r => r != row && !r[0].Equals(row[0], StringComparison.OrdinalIgnoreCase) && Situation(r[0]) == at
                && KeysOf(r[1]).Exists(k => k.Equals(name, StringComparison.OrdinalIgnoreCase)));
        }

        // Swap: the keys a row that had `name` keeps (`keys`, its value): its own without `name`, and, when the key took
        // the place of the changed row's keys (`old`, its keys before; null when it was added beside them), those too, so
        // the two rows trade keys. Its context stays out of it, as Recorded's.
        public static string GaveUp(string keys, string name, string old)
        {
            List<string> have = KeysOf(keys).FindAll(k => !k.Equals(name, StringComparison.OrdinalIgnoreCase));
            if (old != null)
                foreach (string k in KeysOf(old))
                    if (!k.Equals(name, StringComparison.OrdinalIgnoreCase) && !have.Exists(x => x.Equals(k, StringComparison.OrdinalIgnoreCase))) have.Add(k);
            return string.Join(", ", have.ToArray());
        }

        // The question before `name` goes to a row (labelled `label`) while `others` of its situation have it.
        public static string InUse(string name, string label, List<string[]> others, bool classic)
        {
            List<string> names = others.ConvertAll(r => Label(r[0], classic));
            string them = string.Join(", ", names.ToArray());
            return name + " is already the key of " + them + " in this situation. Swap gives " + (names.Count == 1 ? "it" : "them") + " the keys "
                + label + " had instead; Keep both makes " + name + " do both.";
        }

        // The situation a row's keys work in, for the editor's list (1.4: "per situation, like F10's Controls page"): a
        // controller button's row in every situation the button works in; an action by its name's part.
        public static readonly string[] Situations = { "General (every situation)", "On foot", "Driving", "Cycling", "Flying", "Parachute", "Menus and map", "Unnamed actions" };

        public static string Situation(string key)
        {
            for (int i = 0; i < PadNames.GetLength(0); i++) if (PadNames[i, 0].Equals(key, StringComparison.OrdinalIgnoreCase)) return Situations[0];
            string k = (key.StartsWith("Axis ", StringComparison.OrdinalIgnoreCase) ? key.Substring(5) : key).Trim().ToUpperInvariant();
            if (k.StartsWith("INPUT_0X", StringComparison.Ordinal)) return Situations[7];
            if (k.Contains("PARACHUTE")) return Situations[5];
            if (k.Contains("VEH_FLY") || k.Contains("VEH_PLANE")) return Situations[4];
            if (k.Contains("PUSHBIKE")) return Situations[3];
            if (k.Contains("VEH_")) return Situations[2];
            if (k.Contains("FRONTEND_") || k.Contains("CURSOR_") || k.Contains("MAP_MENU")) return Situations[6];
            return Situations[1];
        }

        // The keys the default layout (or Classic's) gives a row ("" none).
        public static string DefaultKeys(string name, bool classic)
        {
            string[] r = Rows(Default(classic)).Find(x => x[0].Equals(name, StringComparison.OrdinalIgnoreCase));
            return r == null ? "" : r[1].Split('@')[0].Trim();
        }

        // The editor: the situations at the left; at the right a line an action of the one picked: its keys (click, then
        // a key, mouse button or wheel notch; Esc cancels, Backspace clears), + to add a key, Reset to the layout's. A key
        // another action of the situation has is asked about first (Swap, Keep both, Cancel).
        // Each change is written to `path` at once (the lines it does not show kept). Returns why the file could not be
        // written (null: every change was).
        // The screenshots (Shots): the editor made and handed over instead of shown.
        public static Action<Form> Preview;

        public static string Edit(IWin32Window owner, string path)
        {
            string text = File.Exists(path) ? File.ReadAllText(path) : Default(false);
            bool classic = Classic(text);
            string failed = null;
            using (Form f = new QuietForm())
            {
                f.Text = "Key bindings";
                f.StartPosition = FormStartPosition.CenterParent;
                f.BackColor = Theme.Base;
                f.ForeColor = Theme.Text;
                f.AutoScaleMode = AutoScaleMode.None;
                f.MinimizeBox = false;
                f.KeyPreview = true;
                Icon mark = Theme.AppIcon();
                if (mark != null) f.Icon = mark;
                f.HandleCreated += delegate { Theme.DarkFrame(f.Handle); };
                f.ClientSize = new Size(Theme.S(900), Theme.S(600));
                f.MinimumSize = new Size(Theme.S(700), Theme.S(420));

                CardStack left = new CardStack();
                UnderList situations = new UnderList(Situations);
                situations.AccessibleName = "Situations";
                left.Add(situations);
                Label head = Theme.Label("", Theme.Strong, Theme.Text);
                Label hint = Theme.Label("Click an action's keys and press a key or mouse button: Esc cancels, Backspace clears. + adds a key. A key another action of the situation has asks first: Swap, Keep both or Cancel. Letters count by their place on a US keyboard (the same keys on every layout). Written to bindings.ini at once; F10's Controls page shows the same.", Theme.Small, Theme.Dim);
                Panel scroll = new Panel();
                scroll.AutoScroll = true; scroll.BackColor = Theme.Surface;
                scroll.HandleCreated += delegate { Theme.DarkScroll(scroll); };
                Button resetSituation = Theme.Button("Reset situation", false), resetAll = Theme.Button("Reset all", false), close = Theme.Button("Close", true);
                f.Controls.AddRange(new Control[] { left, head, hint, scroll, resetSituation, resetAll, close });

                Button recording = null;   // the keys button taking the next key
                bool adding = false;
                List<string[]> rows = Rows(text);
                Action<string[], string> write = delegate(string[] row, string keys)
                {
                    try
                    {
                        text = SetRow(text, row[0], keys);
                        File.WriteAllText(path, text, new UTF8Encoding(false));
                        row[1] = keys;
                    }
                    catch (Exception e) { failed = "bindings.ini could not be written: " + e.Message; hint.Text = failed; hint.ForeColor = Theme.Warn; }
                };
                Action show = null;
                Action<string> take = delegate(string name)
                {
                    if (recording == null) return;
                    string[] row = (string[])recording.Tag;
                    string before = row[1].Split('@')[0].Trim();
                    string now = name == null ? "" : Recorded(before, name, adding);
                    // A key another action of the situation has: Swap, Keep both or Cancel.
                    List<string[]> meets = name == null || now == before ? new List<string[]>() : Meets(rows, row, name);
                    if (meets.Count > 0)
                    {
                        int picked = Ask.Choose(f, name + " is in use", InUse(name, Label(row[0], classic), meets, classic), "Swap", "Keep both", "Cancel");
                        if (picked != 0 && picked != 1) { recording = null; show(); return; }
                        if (picked == 0) foreach (string[] o in meets) write(o, GaveUp(o[1], name, adding ? null : before));
                    }
                    write(row, now);
                    recording = null;
                    show();
                };
                show = delegate
                {
                    string at = situations.Current;
                    head.Text = at;
                    scroll.SuspendLayout();
                    List<Control> gone = new List<Control>();
                    foreach (Control c in scroll.Controls) gone.Add(c);
                    scroll.Controls.Clear();
                    foreach (Control c in gone) c.Dispose();
                    int y = Theme.S(8), h = Flows.ButtonH, w = scroll.ClientSize.Width - SystemInformation.VerticalScrollBarWidth - Theme.S(8);
                    int resetW = TextRenderer.MeasureText("Reset", Theme.Body).Width, plusW = TextRenderer.MeasureText("+", Theme.Body).Width;
                    int keyW = Math.Max(Theme.S(160), w * 34 / 100), labelW = Math.Max(Theme.S(120), w - keyW - Theme.S(16 + 16 + 28 + 8) - plusW - resetW);
                    foreach (string[] r in rows)
                    {
                        if (Situation(r[0]) != at) continue;
                        string[] row = r;
                        Label name = Theme.Label(Label(r[0], classic), Theme.Body, Theme.Text);
                        name.AutoSize = false; name.AutoEllipsis = true; name.TextAlign = ContentAlignment.MiddleLeft;
                        name.SetBounds(Theme.S(16), y, labelW, h);
                        Button keys = Theme.Button(r[1].Split('@')[0].Trim().Length == 0 ? "(none)" : r[1].Split('@')[0].Trim(), false);
                        keys.Tag = row;
                        // Screen readers: the action and its keys (the button shows only the keys).
                        Speak.Name(keys, Label(r[0], classic) + ": " + keys.Text, "Enter to change, then press a key: Esc cancels, Backspace clears.");
                        keys.SetBounds(Theme.S(16) + labelW, y, keyW, h);
                        keys.Click += delegate { recording = keys; adding = false; keys.Text = "Press a key…"; };
                        keys.MouseUp += delegate(object o, MouseEventArgs e) { if (recording == keys && e.Button != MouseButtons.Left) take(ButtonName(e.Button)); };
                        Label plus = Theme.Label("+", Theme.Body, Theme.Dim);
                        plus.Cursor = Cursors.Hand;
                        plus.Location = new Point(keys.Right + Theme.S(16), y + (h - plus.PreferredHeight) / 2);
                        plus.Click += delegate { recording = keys; adding = true; keys.Text = "Press a key to add…"; };
                        Label reset = Theme.Label("Reset", Theme.Body, Theme.Dim);
                        reset.Cursor = Cursors.Hand;
                        reset.Location = new Point(keys.Right + Theme.S(16) + plusW + Theme.S(28), y + (h - reset.PreferredHeight) / 2);
                        reset.Click += delegate { write(row, DefaultKeys(row[0], classic)); show(); };
                        scroll.Controls.AddRange(new Control[] { name, keys, plus, reset });
                        y += h + Theme.S(8);
                    }
                    scroll.ResumeLayout();
                };
                situations.Picked += delegate { recording = null; show(); };
                f.KeyDown += delegate(object o, KeyEventArgs e)
                {
                    // Esc closes the editor when no key is being recorded (every key is written at once); while one
                    // is, it cancels the recording.
                    if (recording == null) { if (e.KeyCode == Keys.Escape) { e.Handled = true; f.Close(); } return; }
                    e.Handled = true; e.SuppressKeyPress = true;
                    if (e.KeyCode == Keys.Escape) { recording = null; show(); return; }
                    if (e.KeyCode == Keys.Back && !adding) { take(null); return; }
                    take(KeyName((int)e.KeyCode));
                };
                f.MouseWheel += delegate(object o, MouseEventArgs e) { if (recording != null) take(e.Delta > 0 ? "WheelUp" : "WheelDown"); };
                resetSituation.Click += delegate
                {
                    foreach (string[] r in rows) if (Situation(r[0]) == situations.Current) write(r, DefaultKeys(r[0], classic));
                    show();
                };
                resetAll.Click += delegate
                {
                    if (!Ask.Show(f, new Question { Title = "Reset all", Does = "Puts every key back to the layout of the game's " + (classic ? "Classic" : "Default") + " control scheme.",
                        Changes = path, Undo = "your file is kept as bindings.ini.bak", Go = "Reset all", Stay = "Cancel", Warning = true })) return;
                    try { Reset(path, classic); text = File.ReadAllText(path); rows = Rows(text); }
                    catch (Exception e) { failed = "bindings.ini could not be written: " + e.Message; }
                    show();
                };
                close.Click += delegate { f.Close(); };
                f.CancelButton = null;
                Action lay = delegate
                {
                    int pad = Theme.S(16), cw = f.ClientSize.Width, ch = f.ClientSize.Height, lw = Theme.S(216), bh = Flows.ButtonH + Theme.S(4);
                    int bottom = ch - pad - bh;
                    left.Location = new Point(pad, pad);
                    left.Flow(lw);
                    left.Height = bottom - Theme.S(12) - pad;
                    int x = pad + lw + Theme.S(20), rw = cw - x - pad;
                    head.Location = new Point(x, pad);
                    hint.MaximumSize = new Size(rw, 0);
                    hint.Location = new Point(x, head.Bottom + Theme.S(10));
                    scroll.SetBounds(x, hint.Bottom + Theme.S(12), rw, bottom - Theme.S(12) - hint.Bottom - Theme.S(12));
                    int cwid = Math.Max(Theme.S(110), ButtonRow.Natural(close));
                    close.SetBounds(cw - pad - cwid, bottom, cwid, bh);
                    int aw = ButtonRow.Natural(resetAll);
                    resetAll.SetBounds(close.Left - Theme.S(10) - aw, bottom, aw, bh);
                    int sw = ButtonRow.Natural(resetSituation);
                    resetSituation.SetBounds(resetAll.Left - Theme.S(10) - sw, bottom, sw, bh);
                };
                f.Resize += delegate { lay(); show(); };
                situations.Current = Situations[1];
                lay();
                show();
                if (Preview != null) { f.Shown += delegate { lay(); show(); }; Preview(f); return null; }
                f.ShowDialog(owner);
            }
            return failed;
        }
    }
}
