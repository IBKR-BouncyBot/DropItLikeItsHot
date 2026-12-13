// Further switches checked as they are typed (1.4): a line with a problem shows in yellow (no '=', or a name larp
// doesn't know), and says why under the box. Nothing is refused: a name the list lacks may be a switch added since,
// or one larp makes from parts. The known names are larp's own: every "LARP_..." in its Rust sources, listed in
// launcher\known-switches.txt by scripts\known-switches.ps1 and built into the launcher (the launcher tests check the
// list against the sources).
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;

namespace Larp
{
    static class Switches
    {
        static HashSet<string> known;

        // larp's switch names (empty when the launcher was built without the list: then no name is marked).
        public static HashSet<string> Known
        {
            get
            {
                if (known != null) return known;
                known = new HashSet<string>(StringComparer.Ordinal);
                try
                {
                    using (Stream s = Assembly.GetExecutingAssembly().GetManifestResourceStream("known-switches.txt"))
                        if (s != null)
                            using (StreamReader r = new StreamReader(s))
                            {
                                string line;
                                while ((line = r.ReadLine()) != null) if (line.Trim().Length > 0) known.Add(line.Trim());
                            }
                }
                catch (Exception) { }
                return known;
            }
        }

        // A line of Further switches with a problem: its number (from 1) and what is wrong.
        public class Problem { public int Line; public string Text; }

        // A switch's name as larp gets it: upper case, LARP_ in front.
        public static string Full(string name)
        {
            name = name.Trim().ToUpperInvariant();
            return name.StartsWith("LARP_", StringComparison.Ordinal) ? name : "LARP_" + name;
        }

        // The problems of Further switches' text (Settings.ExtraItems reads it): a line that is not NAME=value, and each
        // NAME that `names` lacks (none when `names` is empty).
        public static List<Problem> Check(string text, ICollection<string> names)
        {
            List<Problem> problems = new List<Problem>();
            string[] lines = (text ?? "").Replace("\r", "").Split('\n');
            for (int n = 0; n < lines.Length; n++)
            {
                string line = lines[n].Trim();
                if (line.Length == 0 || line.StartsWith("#")) continue;
                if (line.IndexOf('=') <= 0) { problems.Add(new Problem { Line = n + 1, Text = "no '=': write NAME=value (for example REFLEX=boost)" }); continue; }
                if (names.Count == 0) continue;
                foreach (string item in Settings.ExtraItems(line))
                {
                    string name = Full(item.Substring(0, item.IndexOf('=')));
                    if (!names.Contains(name)) problems.Add(new Problem { Line = n + 1, Text = name + " is not a switch larp knows (a typo?). It is given to the game anyway." });
                }
            }
            return problems;
        }

        // Further switches' text with `name` (LARP_ in front or not) set to `value`: every item of that name taken out,
        // one NAME=value line added at the end; the other lines and items kept as they were.
        public static string With(string extra, string name, string value)
        {
            string full = Full(name);
            List<string> lines = new List<string>();
            foreach (string raw in (extra ?? "").Replace("\r", "").Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length == 0 || line.StartsWith("#") || line.IndexOf('=') <= 0) { if (raw.Length > 0) lines.Add(raw); continue; }
                List<string> items = Settings.ExtraItems(line), kept = items.FindAll(i => Full(i.Substring(0, i.IndexOf('='))) != full);
                if (kept.Count == items.Count) lines.Add(raw);
                else if (kept.Count > 0) lines.Add(string.Join(" ", kept.ToArray()));
            }
            lines.Add(full + "=" + value);
            return string.Join("\n", lines.ToArray());
        }
    }
}
