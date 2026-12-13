// VISE's parts on the Add-ons tab (owner 12-12): its plugins and scripts, each on or off, the VISE way. VISE loads only
// the files directly in plugins\ (*.asi) and scripts\ (*.luau; its core and vise-luau.asi scan no subfolder), so a part
// is turned off by moving it into a folder beside them and on by moving it back; nothing is deleted:
// - plugins: off in plugins\.disabled\ (VISE's own convention, its launcher-integration docs); dilih-stable 1.4.0 used
//   plugins\disabled\ (no dot): a plugin there counts as off and is moved into .disabled\ once (Migrate);
// - scripts: off in scripts\.disabled\ (VISE's in-game menu and vise-manage do the same). VISE runs at most max_scripts
//   (vise.ini [luau], 8 by default): turning on one more is refused, as VISE's menu does.
// The examples (scripts\examples\) are left to VISE's in-game menu (owner 12-12): the card only says where they are.
// VISE's own plugins are those VISE-files.txt names; every other plugin, and every script but ours (autosave.luau), is
// the player's own. scripts\examples\ and scripts\lib\ are not listed: VISE never runs them by themselves.
// The first time VISE is turned on, all its plugins start off (AllPluginsOff); the player turns on each.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;

namespace Larp
{
    static class ViseParts
    {
        public const string FirstOnKey = "vise_parts";   // "off": the plugins were turned off at the first turn-on; "kept"
        public const string PluginsOff = @"plugins\.disabled", PluginsOffOld = @"plugins\disabled", ScriptsOff = @"scripts\.disabled";
        public const string Luau = "vise-luau.asi";   // VISE's plugin that runs the Luau scripts (the autosave too)

        public class Part
        {
            public string Name, Rel;      // the file's name; where it is now (from bin\vise\)
            public bool Plugin, On, Own;
            public string About { get { return Describe(this); } }
        }

        // The plugins and scripts in VISE's folder `dir`: plugins first, VISE's own before the player's, then by name.
        public static List<Part> List(string dir)
        {
            List<Part> l = new List<Part>();
            HashSet<string> vises = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (string line in Lines(Path.Combine(dir, Addons.ViseRecord)))
            {
                int at = line.IndexOf("  ", StringComparison.Ordinal);
                if (at > 0) vises.Add(Path.GetFileName(line.Substring(at + 2).Trim()));
            }
            Add(l, dir, "plugins", "*.asi", true, true, vises);
            Add(l, dir, PluginsOff, "*.asi", true, false, vises);
            Add(l, dir, PluginsOffOld, "*.asi", true, false, vises);
            Add(l, dir, "scripts", "*.luau", false, true, vises);
            Add(l, dir, ScriptsOff, "*.luau", false, false, vises);
            l.Sort((a, b) => a.Plugin != b.Plugin ? (a.Plugin ? -1 : 1) : a.Own != b.Own ? (a.Own ? 1 : -1) : string.Compare(a.Name, b.Name, StringComparison.OrdinalIgnoreCase));
            return l;
        }

        static IEnumerable<string> Lines(string file)
        {
            try { return File.Exists(file) ? File.ReadAllLines(file) : new string[0]; }
            catch (IOException) { return new string[0]; }
        }

        static void Add(List<Part> l, string dir, string sub, string pattern, bool plugin, bool on, HashSet<string> vises)
        {
            string d = Path.Combine(dir, sub);
            string[] files;
            try { files = Directory.Exists(d) ? Directory.GetFiles(d, pattern, SearchOption.TopDirectoryOnly) : new string[0]; }
            catch (IOException) { return; }
            catch (UnauthorizedAccessException) { return; }
            foreach (string f in files)
            {
                string name = Path.GetFileName(f);
                // GetFiles("*.asi") also matches "x.asi.old"-like 8.3 names: only the exact extension.
                if (!name.EndsWith(pattern.Substring(1), StringComparison.OrdinalIgnoreCase)) continue;
                // The same file on and off: the one that is on counts (VISE runs it).
                if (l.Exists(p => p.Plugin == plugin && p.Name.Equals(name, StringComparison.OrdinalIgnoreCase))) continue;
                l.Add(new Part { Name = name, Rel = sub + "\\" + name, Plugin = plugin, On = on,
                    Own = plugin ? !vises.Contains(name) : !name.Equals(Autosave.Name, StringComparison.OrdinalIgnoreCase) });
            }
        }

        // What a part is, in plain words.
        public static string Describe(Part p)
        {
            switch (p.Name.ToLowerInvariant())
            {
                case "vise-menu.asi": return "VISE's in-game menu (F4 or Insert): trainer, scripts list and examples.";
                case "vise-luau.asi": return "Runs the Luau scripts in scripts\\. Needed for the autosave and every other script.";
                case "vise-vfs.asi": return "File mods: loads replacement files from mods\\ and mods\\stream\\.";
                case "vise-mnk.asi": return "VISE's own keyboard and mouse. It fights larp's keyboard and mouse: leave it off unless you turn larp's off.";
                case "autosave.luau": return "dilih-stable's autosave: a save every 5 minutes into your normal slots.";
            }
            return p.Plugin ? "A plugin of your own (plugins\\)." : "A script of your own (scripts\\).";
        }

        // How many scripts VISE runs at most (vise.ini [luau] max_scripts, 8 when not set).
        public static int MaxScripts(string dir)
        {
            bool luau = false;
            foreach (string raw in Lines(Path.Combine(dir, "vise.ini")))
            {
                string line = raw.Trim();
                if (line.StartsWith("[")) { luau = line.Equals("[luau]", StringComparison.OrdinalIgnoreCase); continue; }
                Match m = Regex.Match(line, @"^max_scripts\s*=\s*(\d+)");
                int n;
                if (luau && m.Success && int.TryParse(m.Groups[1].Value, out n)) return Math.Max(1, Math.Min(64, n));
            }
            return 8;
        }

        // Part `p` turned on or off by moving its file (never deleted, never over another file). Null when done, else why
        // not (the player is told).
        public static string Set(string dir, Part p, bool on)
        {
            if (p.On == on) return null;
            string to = on ? (p.Plugin ? "plugins" : "scripts") : (p.Plugin ? PluginsOff : ScriptsOff);
            if (on && !p.Plugin)
            {
                int running = List(dir).FindAll(x => !x.Plugin && x.On).Count, max = MaxScripts(dir);
                if (running >= max) return "VISE runs at most " + max + " scripts (max_scripts in vise.ini): turn one off first.";
            }
            string from = Path.Combine(dir, p.Rel), dest = Path.Combine(Path.Combine(dir, to), p.Name);
            if (File.Exists(dest)) return to + "\\" + p.Name + " is there already: move one of them away first.";
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(dest));
                File.Move(from, dest);
            }
            catch (IOException e) { return e.Message; }
            catch (UnauthorizedAccessException e) { return e.Message; }
            p.Rel = to + "\\" + p.Name;
            p.On = on;
            return null;
        }

        // 1.4.0's plugins\disabled\ moved into VISE's plugins\.disabled\ (a file of that name there already: left where it
        // is). The names moved.
        public static List<string> Migrate(string dir)
        {
            List<string> moved = new List<string>();
            string old = Path.Combine(dir, PluginsOffOld), to = Path.Combine(dir, PluginsOff);
            if (!Directory.Exists(old)) return moved;
            try
            {
                foreach (string f in Directory.GetFiles(old))
                {
                    string dest = Path.Combine(to, Path.GetFileName(f));
                    if (File.Exists(dest)) continue;
                    Directory.CreateDirectory(to);
                    File.Move(f, dest);
                    moved.Add(Path.GetFileName(f));
                }
                if (Directory.GetFileSystemEntries(old).Length == 0) Directory.Delete(old);
            }
            catch (IOException ex) { Store.Warn("VISE: plugins\\disabled\\ could not be moved into .disabled\\", ex); }
            catch (UnauthorizedAccessException ex) { Store.Warn("VISE: plugins\\disabled\\ could not be moved into .disabled\\", ex); }
            return moved;
        }

        // The first turn-on: every plugin moved off (into plugins\.disabled\). The names turned off.
        public static List<string> AllPluginsOff(string dir)
        {
            List<string> off = new List<string>();
            foreach (Part p in List(dir))
                if (p.Plugin && p.On && Set(dir, p, false) == null) off.Add(p.Name);
            return off;
        }
    }
}
