// The autosave script, opt-in (owner 12-12: "not auto-installed"). The package keeps it in bin\vise-scripts\, outside
// VISE's folder (VISE is not in the package; installing or removing VISE never touches it, and VISE runs only the .luau
// files in bin\vise\scripts\); the VISE page installs it into
// scripts\ and turns it on or off like every script (ViseParts: off is scripts\.disabled\). Nothing else puts it there: neither Update to X.Y (the package has no scripts\autosave.luau)
// nor VISE's own Update or Verify (its bundle has no such script). A player who already has it in scripts\ (1.4.0 put it
// there) keeps it, shown as installed.
using System;
using System.IO;
using System.Text.RegularExpressions;

namespace Larp
{
    static class Autosave
    {
        public const string Name = "autosave.luau";

        // The package's copy, and where VISE runs it, for the larp.exe at `larp`.
        public static string Optional(string larp) { return Path.Combine(Path.Combine(Path.GetDirectoryName(larp), "vise-scripts"), Name); }
        public static string Script(string larp) { return Path.Combine(Path.Combine(Path.Combine(Path.GetDirectoryName(larp), "vise"), "scripts"), Name); }

        public static bool Installed(string larp) { return larp != null && File.Exists(Script(larp)); }

        // What the script does, from its own settings (interval_s, first_delay_s, retry_s); null when it is not there.
        public static string About(string script)
        {
            string text;
            try { text = File.ReadAllText(script); }
            catch (IOException) { return null; }
            catch (UnauthorizedAccessException) { return null; }
            int every = Number(text, "interval_s", 300), first = Number(text, "first_delay_s", 120), retry = Number(text, "retry_s", 20);
            return "Saves the game by itself every " + Time(every) + " of real time, the first " + Time(first) + " after loading; when the game refuses (a menu, a mission moment) it tries again "
                + Time(retry) + " later. The saves go into your normal save slots (Saves tab). It runs only while VISE is on.";
        }

        static int Number(string text, string key, int otherwise)
        {
            Match m = Regex.Match(text, @"\b" + key + @"\s*=\s*(\d+)");
            int n;
            return m.Success && int.TryParse(m.Groups[1].Value, out n) && n > 0 ? n : otherwise;
        }

        public static string Time(int s)
        {
            if (s % 60 == 0) { int m = s / 60; return m + (m == 1 ? " minute" : " minutes"); }
            return s + " seconds";
        }

        // Put in from the package's copy (checked), off: into scripts\.disabled\, which the card then turns on the VISE way
        // (ViseParts.Set, which keeps to VISE's script limit). Throws when the package's copy is missing.
        public static void Install(string larp)
        {
            string from = Optional(larp);
            if (!File.Exists(from)) throw new FileNotFoundException("the package's copy is missing (" + from + "): unzip the package again");
            string vise = Path.Combine(Path.GetDirectoryName(larp), "vise");
            Seed.CopyChecked(from, Path.Combine(Path.Combine(vise, ViseParts.ScriptsOff), Name));
        }

        // Whether it is in scripts\ or scripts\.disabled\ (installed, on or off).
        public static bool Present(string larp)
        {
            string vise = Path.Combine(Path.GetDirectoryName(larp), "vise");
            return File.Exists(Script(larp)) || File.Exists(Path.Combine(Path.Combine(vise, ViseParts.ScriptsOff), Name));
        }
    }
}
