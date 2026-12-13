// The Add-ons tab's records (1.4): Install writes which files it put in place and their SHA-256 (a manifest beside the
// add-on), Verify checks the files against it, Remove deletes those files only (one the player changed since stays,
// and is said), never the player's own (VISE's vise.ini, scripts and mods). An add-on installed by hand or before 1.4
// has no record: Install/Update makes one.
using System;
using System.Collections.Generic;
using System.IO;
using System.Security.Cryptography;
using System.Text;

namespace Larp
{
    static class Addons
    {
        public const string MfgRecord = @"mfg\MFGUnlocker-files.txt";   // under bin\, paths in it from bin\
        public const string ViseRecord = "VISE-files.txt";               // in bin\vise\, paths in it from there

        public static string Sha(string file)
        {
            using (SHA256 h = SHA256.Create())
            using (FileStream f = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                return BitConverter.ToString(h.ComputeHash(f)).Replace("-", "");
        }

        // The record `record` of the files `rels` (from `dir`) as they are now: "<sha256>  <path>" a line.
        public static void Write(string record, string dir, IEnumerable<string> rels)
        {
            StringBuilder b = new StringBuilder();
            foreach (string rel in rels)
            {
                string f = Path.Combine(dir, rel);
                if (File.Exists(f)) b.Append(Sha(f)).Append("  ").Append(rel).Append("\r\n");
            }
            Directory.CreateDirectory(Path.GetDirectoryName(record));
            File.WriteAllText(record, b.ToString(), new UTF8Encoding(false));
        }

        // The record's lines: (path, sha256); null when there is no record.
        public static List<KeyValuePair<string, string>> Read(string record)
        {
            if (!File.Exists(record)) return null;
            List<KeyValuePair<string, string>> lines = new List<KeyValuePair<string, string>>();
            foreach (string raw in File.ReadAllLines(record))
            {
                string line = raw.Trim();
                if (line.Length < 67 || !MfgUnlocker.Hex(line.Substring(0, 64))) continue;
                string rel = line.Substring(64).Trim();
                // Only paths inside the add-on's folder.
                if (rel.Length == 0 || rel.Contains("..") || Path.IsPathRooted(rel) || rel.IndexOf(':') >= 0) continue;
                lines.Add(new KeyValuePair<string, string>(rel, line.Substring(0, 64).ToUpperInvariant()));
            }
            return lines;
        }

        // What Verify says: null when there is no record; else the files that are missing or changed ("" none) and
        // how many the record has.
        public static string Verify(string record, string dir, out int count)
        {
            count = 0;
            List<KeyValuePair<string, string>> lines = Read(record);
            if (lines == null) return null;
            count = lines.Count;
            List<string> bad = new List<string>();
            foreach (KeyValuePair<string, string> l in lines)
            {
                string f = Path.Combine(dir, l.Key);
                if (!File.Exists(f)) bad.Add(l.Key + " (missing)");
                else if (Sha(f) != l.Value) bad.Add(l.Key + " (changed)");
            }
            return string.Join(", ", bad.ToArray());
        }

        // Deletes the record's files that are as installed, except those `keep` names (the player's); then the record
        // and `extra` (a version file). Returns the files left because they were changed (empty: none). No record:
        // nothing is deleted (null).
        public static List<string> Remove(string record, string dir, Predicate<string> keep, params string[] extra)
        {
            List<KeyValuePair<string, string>> lines = Read(record);
            if (lines == null) return null;
            List<string> left = new List<string>();
            foreach (KeyValuePair<string, string> l in lines)
            {
                if (keep != null && keep(l.Key)) continue;
                string f = Path.Combine(dir, l.Key);
                if (!File.Exists(f)) continue;
                if (Sha(f) != l.Value) { left.Add(l.Key); continue; }
                File.Delete(f);
            }
            File.Delete(record);
            foreach (string e in extra) if (e != null && File.Exists(e)) File.Delete(e);
            return left;
        }

        // VISE's files the player keeps when VISE is removed: vise.ini, scripts\ and mods\.
        public static bool ViseKeeps(string rel)
        {
            string r = rel.Replace('/', '\\').ToLowerInvariant();
            return r == "vise.ini" || r.StartsWith("scripts\\", StringComparison.Ordinal) || r.StartsWith("mods\\", StringComparison.Ordinal);
        }
    }
}
