// A data folder made from the install where it lacks something (1.4: "if they don't exist make them from the install").
// Since the owner's 12-12 decision the data folder is the install's own data\ by default, where this does nothing; it
// still fills a Data folder chosen elsewhere, or 1.4.0's %LOCALAPPDATA%\dilih-stable\data while that is used (Relocate),
// from the install's data\ (an older version's saves). The package itself has no data\ folder (#427: a tool that
// replaced an install's data\ with the package's took the saves with it); the default settings.ini is built into the
// launcher and is in bin\defaults\ for larp.exe, and the first start writes it where there is none:
// - saves: when the user folder has no save files and the install's data\ has some, its files are copied in (not its
//   temp\ folders and logs), each checked (size and SHA-256). The install's copy is left as it is.
// - settings.ini: a title's settings.ini the user folder lacks is copied from the install's; with none there either, the
//   launcher's built-in copy of the package's default settings.ini is written.
// Nothing that is in the user folder is ever overwritten: what is there wins. larp.exe started without the launcher does
// the same (larp-core seed.rs). Copies that are checked: each file copied beside its place, compared with the original,
// then put in place.
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;

namespace Larp
{
    static partial class Seed
    {
        // What Data did: files and save files copied, settings.ini copied or written, other saves left in the install, a
        // failure; Lines says it (for the log; the first, when saves came, for the player).
        public class Result
        {
            public int Files, Saves;
            public bool Settings, BuiltIn, OtherSaves;
            public string Error;
            public readonly List<string> Lines = new List<string>();
        }

        // Whether settings.ini `ini` holds settings from before: it is there and is not the package's default one (which
        // the first start, or an older package, put there: a fresh install is still asked).
        public static bool FromBefore(string ini)
        {
            if (!File.Exists(ini)) return false;
            string builtIn = BuiltInIni();
            if (builtIn == null) return true;
            try { return File.ReadAllText(ini).Replace("\r\n", "\n").Trim() != builtIn.Replace("\r\n", "\n").Trim(); }
            catch (IOException) { return true; }
        }

        // The user folder `to` made from the install's data folder `from` (null or missing: none) where it lacks something;
        // `defaultIni` (null: none) written as <TitleId>\settings.ini when neither has that.
        public static Result Data(string from, string to, string defaultIni)
        {
            Result r = new Result();
            if (from != null && (!Directory.Exists(from) || Same(from, to))) from = null;
            bool userSaves = CarryOver.HasSaves(to), installSaves = from != null && CarryOver.HasSaves(from);
            if (installSaves && !userSaves)
            {
                foreach (string f in Directory.GetFiles(from, "*", SearchOption.AllDirectories))
                {
                    string rel = f.Substring(from.Length).TrimStart('\\', '/');
                    string dest = Path.Combine(to, rel);
                    if (Skip(rel) || File.Exists(dest)) continue;
                    try
                    {
                        CopyChecked(f, dest);
                        r.Files++;
                        if (IsSave(rel)) r.Saves++;
                    }
                    catch (Exception e) { r.Error = e.Message; }
                }
                if (r.Saves > 0)
                    r.Lines.Add("Your saves were copied to " + to + " (" + r.Saves + " save file" + (r.Saves == 1 ? "" : "s") + " from " + from + ", each checked). The copy in the install folder is left as it is: delete it when you like.");
            }
            else if (installSaves)
            {
                foreach (string f in SaveFiles(from))
                    if (!SameFile(f, Path.Combine(to, f.Substring(from.Length).TrimStart('\\', '/')))) { r.OtherSaves = true; break; }
                if (r.OtherSaves)
                    r.Lines.Add(from + " has other saves than " + to + ": yours in " + to + " were kept and nothing was copied (the install's copy is left as it is).");
            }
            if (from != null)
                foreach (string title in Directory.GetDirectories(from))
                {
                    string ini = Path.Combine(title, "settings.ini"), dest = Path.Combine(Path.Combine(to, Path.GetFileName(title)), "settings.ini");
                    if (!File.Exists(ini) || File.Exists(dest)) continue;
                    try
                    {
                        CopyChecked(ini, dest);
                        r.Settings = true;
                        r.Lines.Add("settings.ini of " + Path.GetFileName(title) + " made from " + ini + ".");
                    }
                    catch (Exception e) { r.Error = e.Message; }
                }
            string own = Path.Combine(Path.Combine(to, Settings.TitleId), "settings.ini");
            if (defaultIni != null && !File.Exists(own))
            {
                try
                {
                    Directory.CreateDirectory(Path.GetDirectoryName(own));
                    string temp = own + ".copying";
                    File.WriteAllText(temp, defaultIni, new UTF8Encoding(false));
                    File.Move(temp, own);
                    r.BuiltIn = true;
                    r.Lines.Add("settings.ini of " + Settings.TitleId + " written with the built-in defaults (no install had one).");
                }
                catch (Exception e) { r.Error = e.Message; }
            }
            // The saves folder, empty when missing (the package has no data\: the first start makes it all).
            if (defaultIni != null)
                try { Directory.CreateDirectory(Path.Combine(Path.GetDirectoryName(own), "saves")); }
                catch (Exception e) { r.Error = e.Message; }
            if (r.Error != null) r.Lines.Add("Not everything could be copied into " + to + ": " + r.Error);
            return r;
        }

        // The package's default settings.ini, built into the launcher (scripts\build-launcher.ps1); null: not built in.
        public static string BuiltInIni()
        {
            using (Stream s = Assembly.GetExecutingAssembly().GetManifestResourceStream("settings.ini"))
            {
                if (s == null) return null;
                using (StreamReader r = new StreamReader(s, Encoding.UTF8)) return r.ReadToEnd();
            }
        }

        // What is never copied: a title's temp\ folder, logs, and our own unfinished copies.
        static bool Skip(string rel)
        {
            string[] parts = rel.Split('\\', '/');
            if (parts.Length > 2 && parts[1].Equals("temp", StringComparison.OrdinalIgnoreCase)) return true;
            string name = parts[parts.Length - 1].ToLowerInvariant();
            return name.EndsWith(".log") || name.EndsWith(".copying") || name.EndsWith(".ini.new");
        }

        // A save file: under a title's saves\ folder (<title id>\saves\...).
        static bool IsSave(string rel)
        {
            string[] parts = rel.Split('\\', '/');
            return parts.Length > 2 && parts[1].Equals("saves", StringComparison.OrdinalIgnoreCase);
        }

        static List<string> SaveFiles(string data)
        {
            List<string> files = new List<string>();
            foreach (string title in Directory.GetDirectories(data))
            {
                string saves = Path.Combine(title, "saves");
                if (Directory.Exists(saves)) files.AddRange(Directory.GetFiles(saves, "*", SearchOption.AllDirectories));
            }
            return files;
        }

        static bool Same(string a, string b)
        {
            return string.Equals(Path.GetFullPath(a).TrimEnd('\\', '/'), Path.GetFullPath(b).TrimEnd('\\', '/'), StringComparison.OrdinalIgnoreCase);
        }

        // `from` copied to `to` (which must not exist), checked, then put in place. Throws, leaving no `to`, when the copy
        // differs or fails.
        public static void CopyChecked(string from, string to)
        {
            if (File.Exists(to)) throw new IOException(to + " is there already: not overwritten");
            Directory.CreateDirectory(Path.GetDirectoryName(to));
            string temp = to + ".copying";
            try
            {
                if (File.Exists(temp)) File.Delete(temp);   // ours, from a copy cut short
                File.Copy(from, temp);
                if (!SameFile(from, temp)) throw new IOException("the copy of " + from + " differs from it");
                File.SetLastWriteTimeUtc(temp, File.GetLastWriteTimeUtc(from));
                File.Move(temp, to);
            }
            finally { try { if (File.Exists(temp)) File.Delete(temp); } catch (Exception) { } }
        }

        // Same size and the same SHA-256.
        public static bool SameFile(string a, string b)
        {
            if (!File.Exists(a) || !File.Exists(b) || new FileInfo(a).Length != new FileInfo(b).Length) return false;
            return Sha(a) == Sha(b);
        }

        public static string Sha(string file)
        {
            using (SHA256 h = SHA256.Create())
            using (FileStream f = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                return BitConverter.ToString(h.ComputeHash(f)).Replace("-", "");
        }
    }
}
