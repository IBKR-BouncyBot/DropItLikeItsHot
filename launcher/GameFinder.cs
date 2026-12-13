// The first start looks for the game before it shows any dialog (1.4): the folder configure.cmd named (game-dir.txt
// in this package or one beside it), then the folders beside this package and one level into each. A game folder is
// one that holds the game's .exe and shaders.rpf. Picking the game refuses larp's own programs and this package's
// files (players picked larp.exe, which then started itself).
using System;
using System.Collections.Generic;
using System.IO;

namespace Larp
{
    static class GameFinder
    {
        // The game's .exe names, the one the package's scripts use first.
        public static readonly string[] Names = { "game_scarlett_master.exe", "game.exe" };

        // The game's .exe in `dir` (null: none there): one of Names with shaders.rpf beside it.
        public static string In(string dir)
        {
            try
            {
                if (string.IsNullOrEmpty(dir) || !Directory.Exists(dir) || !File.Exists(Path.Combine(dir, "shaders.rpf"))) return null;
                foreach (string n in Names) if (File.Exists(Path.Combine(dir, n))) return Path.Combine(dir, n);
            }
            catch (Exception) { }
            return null;
        }

        // The folder a game-dir.txt in `dir` names (null: none).
        static string Named(string dir)
        {
            try
            {
                string f = Path.Combine(dir, "game-dir.txt");
                if (!File.Exists(f)) return null;
                string[] lines = File.ReadAllLines(f);
                return lines.Length > 0 ? lines[0].Trim().Trim('"') : null;
            }
            catch (Exception) { return null; }
        }

        static string[] Dirs(string dir)
        {
            try { return Directory.GetDirectories(dir); }
            catch (Exception) { return new string[0]; }
        }

        // The places looked in, in order, for this package's folder `root`.
        public static List<string> Places(string root)
        {
            List<string> places = new List<string>();
            if (string.IsNullOrEmpty(root)) return places;
            places.Add(Named(root));
            string parent = Path.GetDirectoryName(Path.GetFullPath(root).TrimEnd('\\', '/'));
            if (parent == null) return places;
            foreach (string d in Dirs(parent)) places.Add(Named(d));
            foreach (string d in Dirs(parent))
            {
                places.Add(d);
                foreach (string sub in Dirs(d)) places.Add(sub);
            }
            places.RemoveAll(p => string.IsNullOrEmpty(p));
            return places;
        }

        // The game's .exe found for the package in `root` (null: not found; the player is asked then).
        public static string Find(string root)
        {
            foreach (string dir in Places(root))
            {
                string exe = In(dir);
                if (exe != null && Refuse(exe, root) == null) return exe;
            }
            return null;
        }

        // Why `exe` is not the game (null: it may be): larp's own programs, or a file of this package (`root`).
        public static string Refuse(string exe, string root)
        {
            string name = Path.GetFileName(exe ?? "").ToLowerInvariant();
            if (name == "larp.exe" || name == CpuLevel.AvxName || name == CpuLevel.OldAvxName || Array.IndexOf(Updates.LauncherNames, name) >= 0)
                return "That is dilih-stable's own program, not the game. Pick the game's .exe (game_scarlett_master.exe) in the game's own folder.";
            if (!string.IsNullOrEmpty(root))
            {
                string full = Path.GetFullPath(exe), here = Path.GetFullPath(root).TrimEnd('\\', '/') + "\\";
                if (full.StartsWith(here, StringComparison.OrdinalIgnoreCase))
                    return "That file is in dilih-stable's own folder. Pick the game's .exe (game_scarlett_master.exe) in the game's own folder.";
            }
            return null;
        }
    }
}
