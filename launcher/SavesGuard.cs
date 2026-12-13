// Two guards for the saves (issue #350, 1.4): the Data folder picker refuses a folder that is the game's own data
// (7952987A), its saves or inside them (a Data folder set to the saves folder made the game look one level too deep
// and start a new game), and the bug report's saves-tree.txt lists the names under the saves folder, names only (no
// contents, no sizes, no paths above it), so a report shows where the saves are without carrying them.
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

namespace Larp
{
    static class SavesGuard
    {
        public const int MostNames = 5000;

        static bool UserId(string name)
        {
            return name.Length == 16 && Regex.IsMatch(name, "^[0-9A-Fa-f]{16}$");
        }

        // Why `path` cannot be the Data folder, or null: it is the game's 7952987A folder, a saves folder (a "saves"
        // folder under 7952987A, or one holding a player's 16-digit folder) or inside one of them.
        public static string DataFolderProblem(string path)
        {
            if (string.IsNullOrEmpty(path)) return null;
            string full;
            try { full = Path.GetFullPath(path).TrimEnd('\\', '/'); }
            catch (Exception) { return null; }
            string[] parts = full.Split('\\', '/');
            bool saves = false;
            for (int i = 0; i < parts.Length; i++)
            {
                if (parts[i].Equals(Saves.Title, StringComparison.OrdinalIgnoreCase) || UserId(parts[i])) saves = true;
            }
            string last = parts[parts.Length - 1];
            if (!saves && last.Equals("saves", StringComparison.OrdinalIgnoreCase))
            {
                try { foreach (string d in Directory.GetDirectories(full)) if (UserId(Path.GetFileName(d))) saves = true; }
                catch (Exception) { }
            }
            if (!saves) return null;
            return "Not taken: that folder is the game's own data (" + Saves.Title + ") or its saves, or inside them. The Data folder is the folder that holds "
                + Saves.Title + " (by default the data folder); with a saves folder the game looks for its saves in the wrong place and starts a new game. Nothing was changed.";
        }

        // The names under `saves`, one a line, indented by depth, folders ending in \ (names only; a name holding the
        // Windows user name `user` has it as <user>). At most `most` lines, then how many more.
        public static string Tree(string saves, string user, int most)
        {
            StringBuilder s = new StringBuilder();
            s.AppendLine("Names under the data folder's " + Saves.Title + "\\saves (names only: no contents, no sizes). Folders end in \\.");
            if (saves == null || !Directory.Exists(saves)) { s.AppendLine("(no saves folder)"); return s.ToString(); }
            int lines = 0, more = 0;
            Walk(saves, 0, user, most, s, ref lines, ref more);
            if (lines == 0) s.AppendLine("(empty)");
            if (more > 0) s.AppendLine("... and " + more + " more not listed");
            return s.ToString();
        }

        static void Walk(string dir, int depth, string user, int most, StringBuilder s, ref int lines, ref int more)
        {
            string[] dirs, files;
            try { dirs = Directory.GetDirectories(dir); files = Directory.GetFiles(dir); }
            catch (Exception) { s.AppendLine(new string(' ', 2 * depth) + "(not readable)"); return; }
            Array.Sort(dirs, StringComparer.OrdinalIgnoreCase);
            Array.Sort(files, StringComparer.OrdinalIgnoreCase);
            foreach (string d in dirs)
            {
                if (lines >= most) more++;
                else { s.AppendLine(new string(' ', 2 * depth) + Hide(Path.GetFileName(d), user) + "\\"); lines++; }
                // Links and junctions are named, not followed.
                bool link = false;
                try { link = (File.GetAttributes(d) & FileAttributes.ReparsePoint) != 0; } catch (Exception) { }
                if (!link) Walk(d, depth + 1, user, most, s, ref lines, ref more);
            }
            foreach (string f in files)
            {
                if (lines >= most) { more++; continue; }
                s.AppendLine(new string(' ', 2 * depth) + Hide(Path.GetFileName(f), user));
                lines++;
            }
        }

        static string Hide(string name, string user)
        {
            if (string.IsNullOrEmpty(user) || user.Length < 3) return name;
            return Regex.Replace(name, @"(?<![\w.-])" + Regex.Escape(user) + @"(?![\w.-])", "<user>", RegexOptions.IgnoreCase);
        }
    }
}
