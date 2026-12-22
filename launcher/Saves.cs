// The Saves tab's logic (1.4, the save manager; owner 12-11: "add a save manager to the launcher so users can select
// saves"). The game's saves are larp's XGameSave containers (crates\larp-hle\src\modules\xgamesave.rs):
//   <data>\7952987A\saves\<user, 16 hex>\<configuration>\<name made safe>~<FNV-1a of the name, 16 hex>\v<N>\
//     manifest   larp's: length-prefixed strings, the container's name, its display name, then each blob's name
//     0, 1, ...  the blobs ("Save Game Data", "Save Game Header")
// The game's save slots are the SARC#### containers; Player and SettingsProfileSettings are its profile and go with
// them. A slot's label is the text at the start of its "Save Game Header" blob as the game wrote it (the mission's name,
// "(Autosave) ..."), read only; nothing of a save's contents is ever changed.
//
// Every change (restore, switch a save set, import, duplicate, delete) makes a timestamped backup of all the saves first
// in %LOCALAPPDATA%\dilih-stable\backups\ (saves-<date>-<time>[-why]); nothing is deleted: what goes is moved there.
// Automatic backups (AutoBackUp: before Update & Restart, once a day at Play) go there too; only the last 10 of those stay.
// Save sets: named groups of saves in %LOCALAPPDATA%\dilih-stable\save-sets\<name>\saves; the active set's saves are
// the game's own folder, switching moves them into their set's folder and the chosen set's in.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Text.RegularExpressions;

namespace Larp
{
    static class Saves
    {
        // A save container: its exact name (SARC0015), the label the game gave it, its folder and current version's
        // folder, the user and configuration folders it is in, when it was written and its size.
        public class Slot
        {
            public string Name, Label, Path, Version, User, Config;
            public DateTime When;
            public long Size;
            public bool IsSlot { get { return Name.StartsWith("SARC", StringComparison.OrdinalIgnoreCase); } }
            public bool Autosave { get { return (Label ?? "").StartsWith("(Autosave)", StringComparison.OrdinalIgnoreCase); } }
            // What the list shows: the game's label, else the slot's number.
            public string Shown { get { return !string.IsNullOrEmpty(Label) ? Label : IsSlot && Name.Length > 4 ? "Slot " + Name.Substring(4) : Name; } }
        }
        // A backup: its folder, when it was made, its size and how many files it has, and why ("" or "before ...").
        public class Backup { public string Path, Why; public DateTime When; public long Size; public int Files; }

        public const string Title = "7952987A";
        public const string DefaultSet = "Main";

        // The saves folder of the data folder `data` (data\<title id>\saves).
        public static string In(string data) { return System.IO.Path.Combine(System.IO.Path.Combine(data, Title), "saves"); }

        // The backups folder (1.4: %LOCALAPPDATA%\dilih-stable\backups); Restore lists the launcher's older one too.
        public static string BackupsDir { get { return System.IO.Path.Combine(Settings.UserDir(), "backups"); } }
        public static string OldBackupsDir { get { return System.IO.Path.Combine(Store.Dir, "backups"); } }
        public static string SetsDir { get { return System.IO.Path.Combine(Settings.UserDir(), "save-sets"); } }

        // ---- reading ----

        static string[] Dirs(string d) { try { return Directory.Exists(d) ? Directory.GetDirectories(d) : new string[0]; } catch (Exception) { return new string[0]; } }
        static string[] AllFiles(string d) { try { return Directory.Exists(d) ? Directory.GetFiles(d, "*", SearchOption.AllDirectories) : new string[0]; } catch (Exception) { return new string[0]; } }

        // The files under `d` (0: none or no folder), -1 when they could not be listed: never read as "empty" before a
        // delete (1.4 review).
        public static int FileCount(string d)
        {
            try { return Directory.Exists(d) ? Directory.GetFiles(d, "*", SearchOption.AllDirectories).Length : 0; }
            catch (Exception ex) { Store.Warn("the files in " + d + " could not be listed", ex); return -1; }
        }

        // larp's manifest: length-prefixed (u32 LE) UTF-8 strings; null when it is not one (at least a name and a display name).
        public static List<string> Manifest(byte[] bytes)
        {
            List<string> found = new List<string>();
            int at = 0;
            while (at < bytes.Length)
            {
                if (at + 4 > bytes.Length) return null;
                int len = BitConverter.ToInt32(bytes, at);
                if (len < 0 || len > bytes.Length - at - 4) return null;
                try { found.Add(new UTF8Encoding(false, true).GetString(bytes, at + 4, len)); }
                catch (ArgumentException) { return null; }
                at += 4 + len;
            }
            return found.Count >= 2 ? found : null;
        }

        static byte[] ManifestBytes(List<string> names)
        {
            using (MemoryStream b = new MemoryStream())
            {
                foreach (string text in names) { byte[] t = Encoding.UTF8.GetBytes(text); b.Write(BitConverter.GetBytes(t.Length), 0, 4); b.Write(t, 0, t.Length); }
                return b.ToArray();
            }
        }

        // xgamesave.rs file_name: letters, digits, '-' and '_' stay, every other byte %XX.
        static string FileName(string name)
        {
            StringBuilder b = new StringBuilder();
            foreach (byte c in Encoding.UTF8.GetBytes(name))
                if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-' || c == '_') b.Append((char)c);
                else b.Append('%').Append(c.ToString("X2"));
            return b.ToString();
        }

        // The folder name larp gives container `name` (xgamesave.rs container_dir): its name made safe, at most 100
        // characters, '~', the 64-bit FNV-1a of the exact name in 16 hex digits. larp skips a container whose folder is
        // not this name (#350: an import that the game then did not see).
        public static string ContainerFolder(string name)
        {
            ulong h = 0xcbf29ce484222325UL;
            foreach (byte c in Encoding.UTF8.GetBytes(name)) { h ^= c; h = unchecked(h * 0x100000001b3UL); }
            string readable = FileName(name);
            if (readable.Length > 100) readable = readable.Substring(0, 100);
            return readable + "~" + h.ToString("x16");
        }

        // A container folder's newest complete version (as larp takes it): its folder and manifest strings, or null.
        static string CurrentVersion(string container, out List<string> manifest)
        {
            manifest = null;
            List<KeyValuePair<long, string>> versions = new List<KeyValuePair<long, string>>();
            foreach (string v in Dirs(container))
            {
                Match m = Regex.Match(System.IO.Path.GetFileName(v), "^v([1-9][0-9]{0,17})$");
                if (m.Success) versions.Add(new KeyValuePair<long, string>(long.Parse(m.Groups[1].Value, CultureInfo.InvariantCulture), v));
            }
            versions.Sort((a, b) => b.Key.CompareTo(a.Key));
            foreach (KeyValuePair<long, string> v in versions)
            {
                string mf = System.IO.Path.Combine(v.Value, "manifest");
                if (!File.Exists(mf)) continue;
                List<string> names;
                try { names = Manifest(File.ReadAllBytes(mf)); } catch (IOException) { continue; }
                if (names == null) continue;
                bool whole = true;
                for (int i = 0; i < names.Count - 2; i++) whole &= File.Exists(System.IO.Path.Combine(v.Value, i.ToString(CultureInfo.InvariantCulture)));
                if (!whole) continue;
                manifest = names;
                return v.Value;
            }
            return null;
        }

        // The text the game put in a save's header blob (UTF-16, as "(Autosave) Company Cars"), after some binary bytes:
        // the longest plausible run in its first 512 bytes, read at both byte alignments; "" when there is none (the list
        // then shows "Slot N"). Plausible: printable ASCII or Latin-1, at least three characters, two of them letters,
        // four in five ASCII. (1.4 took the first run of any printable characters at even offsets only, so binary bytes
        // before the label, or a label at an odd offset, showed as CJK characters: "Co" read as U+6F43.)
        public static string HeaderLabel(byte[] header)
        {
            int n = Math.Min(header.Length, 512);
            string best = "";
            for (int start = 0; start < 2; start++)
            {
                StringBuilder run = new StringBuilder();
                for (int i = start; i + 1 < n; i += 2)
                {
                    char c = (char)(header[i] | header[i + 1] << 8);
                    if (c >= ' ' && c <= '~' || c >= '\u00a0' && c <= '\u00ff') { run.Append(c); continue; }
                    best = Better(run.ToString(), best);
                    run.Length = 0;
                }
                best = Better(run.ToString(), best);
            }
            return best;
        }

        // `run` (trimmed) when it is plausible text longer than `best`, else `best`.
        static string Better(string run, string best)
        {
            run = run.Trim();
            if (run.Length < 3 || run.Length <= best.Length) return best;
            int letters = 0, ascii = 0;
            foreach (char c in run) { if (char.IsLetter(c)) letters++; if (c <= '~') ascii++; }
            return letters >= 2 && ascii * 5 >= run.Length * 4 ? run : best;
        }

        // The containers in `saves` (every user and configuration folder), newest first.
        public static List<Slot> List(string saves)
        {
            List<Slot> slots = new List<Slot>();
            foreach (string user in Dirs(saves))
                foreach (string config in Dirs(user))
                    foreach (string c in Dirs(config))
                    {
                        List<string> m;
                        string v = CurrentVersion(c, out m);
                        if (v == null) continue;
                        Slot s = new Slot { Name = m[0], Path = c, Version = v, User = System.IO.Path.GetFileName(user), Config = System.IO.Path.GetFileName(config) };
                        s.When = File.GetLastWriteTime(System.IO.Path.Combine(v, "manifest"));
                        for (int i = 2; i < m.Count; i++)
                        {
                            string blob = System.IO.Path.Combine(v, (i - 2).ToString(CultureInfo.InvariantCulture));
                            try
                            {
                                s.Size += new FileInfo(blob).Length;
                                if (m[i] == "Save Game Header")
                                    using (FileStream f = File.OpenRead(blob))
                                    {
                                        byte[] b = new byte[Math.Min(512, (int)Math.Min(f.Length, 512))];
                                        int got = f.Read(b, 0, b.Length);
                                        Array.Resize(ref b, got);
                                        s.Label = HeaderLabel(b);
                                    }
                            }
                            catch (IOException) { }
                        }
                        slots.Add(s);
                    }
            slots.Sort((a, b) => b.When.CompareTo(a.When));
            return slots;
        }

        // ---- backups ----

        // A backup folder's name for `now` ("saves-20261211-153000", "-<why>" added), the next free one.
        public static string BackupPath(string backups, DateTime now, string why)
        {
            string name = "saves-" + now.ToString("yyyyMMdd-HHmmss", CultureInfo.InvariantCulture) + (string.IsNullOrEmpty(why) ? "" : "-" + why);
            string p = System.IO.Path.Combine(backups, name);
            for (int n = 2; Directory.Exists(p) || File.Exists(p); n++) p = System.IO.Path.Combine(backups, name + "-" + n);
            return p;
        }

        // Back up all: `saves` copied whole into a new folder of `backups`; its path. Nothing there to back up: throws.
        public static string BackUp(string saves, string backups, DateTime now, string why)
        {
            if (AllFiles(saves).Length == 0) throw new InvalidOperationException("there are no saves to back up in " + saves + ".");
            string to = BackupPath(backups, now, why), part = to + ".copying";
            Copy(saves, part);
            Directory.Move(part, to);
            return to;
        }

        // Before a change: a backup when there is anything to keep (null: nothing there).
        public static string BackUpFirst(string saves, string backups, DateTime now, string why)
        {
            return AllFiles(saves).Length == 0 ? null : BackUp(saves, backups, now, "before-" + why);
        }

        // ---- automatic backups (#427): before Update & Restart and once a day at Play, outside the install ----

        public const int AutoKept = 10;
        static readonly Regex Auto = new Regex("^saves-([0-9]{8})-[0-9]{6}-(before-update|daily)(-[0-9]+)?$");

        // `saves` copied into a new folder of `backups` named after `why` (before-update, or daily: at most one a day),
        // the settings.ini beside the saves folder as <that folder>.settings.ini (beside it, so that Restore puts back
        // saves only). Then only the newest `keep` of these automatic backups stay; a backup made by hand or before a
        // change on the Saves tab is never deleted here. Its path (null: no saves there, or today's is made).
        public static string AutoBackUp(string saves, string backups, DateTime now, string why, int keep)
        {
            if (AllFiles(saves).Length == 0) return null;
            string today = now.ToString("yyyyMMdd", CultureInfo.InvariantCulture);
            if (why == "daily")
                foreach (string d in Dirs(backups))
                {
                    Match m = Auto.Match(System.IO.Path.GetFileName(d));
                    if (m.Success && m.Groups[1].Value == today && m.Groups[2].Value == "daily") return null;
                }
            string to = BackUp(saves, backups, now, why);
            string ini = System.IO.Path.Combine(System.IO.Path.GetDirectoryName(saves), "settings.ini");
            if (File.Exists(ini)) File.Copy(ini, to + ".settings.ini", true);
            List<string> auto = new List<string>(Array.FindAll(Dirs(backups), d => Auto.IsMatch(System.IO.Path.GetFileName(d))));
            auto.Sort(StringComparer.OrdinalIgnoreCase);   // the date and time first in the name: oldest first
            for (int i = 0; i < auto.Count - keep; i++)
            {
                Directory.Delete(auto[i], true);
                File.Delete(auto[i] + ".settings.ini");
            }
            return to;
        }

        static void Copy(string from, string to)
        {
            Directory.CreateDirectory(to);
            foreach (string f in Directory.GetFiles(from))
            {
                string t = System.IO.Path.Combine(to, System.IO.Path.GetFileName(f));
                File.Copy(f, t);
                File.SetLastWriteTimeUtc(t, File.GetLastWriteTimeUtc(f));
            }
            foreach (string d in Directory.GetDirectories(from)) Copy(d, System.IO.Path.Combine(to, System.IO.Path.GetFileName(d)));
        }

        // `from` to `to` (which must not exist): renamed on one drive, else copied, checked file by file, then removed.
        static void MoveTree(string from, string to)
        {
            if (Directory.Exists(to)) throw new IOException(to + " is there already.");
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(to));
            if (CarryOver.SameDrive(from, to)) { Directory.Move(from, to); return; }
            string part = to + ".copying";
            if (Directory.Exists(part)) Directory.Delete(part, true);
            Copy(from, part);
            foreach (string f in AllFiles(from))
                if (!Seed.SameFile(f, System.IO.Path.Combine(part, f.Substring(from.Length).TrimStart('\\'))))
                {
                    Directory.Delete(part, true);
                    throw new IOException("the copy of " + f + " differs: nothing was moved.");
                }
            Directory.Move(part, to);
            Directory.Delete(from, true);
        }

        // The backups in `dirs` (the backups folder, and the launcher's older one), newest first.
        public static List<Backup> Backups(params string[] dirs)
        {
            List<Backup> list = new List<Backup>();
            foreach (string backups in dirs)
                foreach (string d in Dirs(backups))
                {
                    string name = System.IO.Path.GetFileName(d);
                    if (!name.StartsWith("saves-", StringComparison.Ordinal) || name.EndsWith(".copying", StringComparison.Ordinal)) continue;
                    DateTime when;
                    if (name.Length < 21 || !DateTime.TryParseExact(name.Substring(6, 15), "yyyyMMdd-HHmmss", CultureInfo.InvariantCulture, DateTimeStyles.None, out when)) when = Directory.GetCreationTime(d);
                    long size = 0;
                    string[] files = AllFiles(d);
                    foreach (string f in files) size += new FileInfo(f).Length;
                    Match why = Regex.Match(name, "^saves-[0-9]{8}-[0-9]{6}-(before-[a-z-]+?|daily|deleted-[A-Za-z0-9]+|replaced-by-[a-z]+)(-[0-9]+)?$");
                    list.Add(new Backup { Path = d, When = when, Size = size, Files = files.Length, Why = why.Success ? why.Groups[1].Value.Replace('-', ' ') : "" });
                }
            list.Sort((a, b) => b.When.CompareTo(a.When));
            return list;
        }

        // Restore: backup `backup` in place of `saves`. The saves there now are kept first as a backup of their own
        // ("-before-restore"; moved into the backups folder, or copied there across drives): never deleted. Returns where
        // the old saves are (null: there were none).
        public static string Restore(string backup, string saves, string backups, DateTime now)
        {
            if (AllFiles(backup).Length == 0) throw new InvalidOperationException("that backup has no files.");
            string incoming = saves + ".restoring";
            if (Directory.Exists(incoming)) throw new InvalidOperationException(incoming + " is there from a restore cut short: move it away first.");
            Copy(backup, incoming);
            string kept = null;
            if (Directory.Exists(saves) && AllFiles(saves).Length > 0)
            {
                kept = BackupPath(backups, now, "before-restore");
                MoveTree(saves, kept);
            }
            else if (Directory.Exists(saves)) Directory.Move(saves, saves + ".empty-" + now.ToString("yyyyMMdd-HHmmss", CultureInfo.InvariantCulture));
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(saves));
            Directory.Move(incoming, saves);
            return kept;
        }

        // A backup of one slot (a deleted one, or one an import or a duplicate replaced): it holds that slot's
        // <user>\<config>\<container> only, and is put back beside the saves there now (PutBack), not in their place.
        public static bool OneSlot(Backup b) { return b.Why.StartsWith("deleted") || b.Why.StartsWith("replaced"); }

        // PutBack: a one-slot backup's container copied back into `saves` (the backup stays), after a backup of all; a
        // slot of that name there now is refused. What came back.
        public static List<string> PutBack(string backup, string saves, string backups, DateTime now)
        {
            List<string> found = new List<string>();
            foreach (string user in Dirs(backup))
                foreach (string config in Dirs(user))
                    foreach (string c in Dirs(config))
                    {
                        string rel = c.Substring(backup.TrimEnd('\\').Length + 1);
                        if (Directory.Exists(System.IO.Path.Combine(saves, rel))) throw new InvalidOperationException("a slot " + System.IO.Path.GetFileName(c) + " is there now: delete or export it first.");
                        found.Add(rel);
                    }
            if (found.Count == 0) throw new InvalidOperationException("that backup has no slot in it.");
            BackUpFirst(saves, backups, now, "put-back");
            foreach (string rel in found) Copy(System.IO.Path.Combine(backup, rel), System.IO.Path.Combine(saves, rel));
            return found;
        }

        // ---- one slot ----

        // The slot's folder from the saves folder (<user>\<configuration>\<container>).
        static string Rel(string saves, Slot s) { return s.Path.Substring(saves.TrimEnd('\\').Length + 1); }

        // Export: the slot's container (its current version) into the zip `zip`, its paths from the saves folder, so an
        // import puts it back where it was.
        public static void Export(string saves, Slot s, string zip)
        {
            string rel = Rel(saves, s).Replace('\\', '/') + "/" + System.IO.Path.GetFileName(s.Version) + "/";
            if (File.Exists(zip)) File.Delete(zip);
            using (ZipArchive z = ZipFile.Open(zip, ZipArchiveMode.Create))
                foreach (string f in Directory.GetFiles(s.Version))
                    z.CreateEntryFromFile(f, rel + System.IO.Path.GetFileName(f), CompressionLevel.Optimal);
        }

        // Delete: the slot's container moved into a backup of its own ("-deleted-<name>"), after a backup of all; where
        // it went.
        public static string Delete(string saves, Slot s, string backups, DateTime now)
        {
            BackUpFirst(saves, backups, now, "delete");
            string to = System.IO.Path.Combine(BackupPath(backups, now, "deleted-" + Regex.Replace(s.Name, "[^A-Za-z0-9]", "")), Rel(saves, s));
            MoveTree(s.Path, to);
            return to;
        }

        // The first free slot name SARC0000..SARC0014 in the slot's configuration folder (SARC0015 is the game's
        // autosave), or null.
        public static string FreeSlot(Slot s)
        {
            List<string> free = FreeSlots(System.IO.Path.GetDirectoryName(s.Path));
            return free.Count == 0 ? null : free[0];
        }

        // The free slot names SARC0000..SARC0014 in configuration folder `config`, in order.
        public static List<string> FreeSlots(string config)
        {
            List<string> free = new List<string>();
            for (int n = 0; n < 15; n++)
            {
                string name = "SARC" + n.ToString("0000", CultureInfo.InvariantCulture);
                List<string> m;
                if (CurrentVersion(System.IO.Path.Combine(config, ContainerFolder(name)), out m) == null) free.Add(name);
            }
            return free;
        }

        // Duplicate: the slot's current version copied as a new container `name` (its blobs as they are; only larp's
        // manifest names it), after a backup of all; the new slot's folder.
        public static string Duplicate(string saves, Slot s, string name, string backups, DateTime now)
        {
            string config = System.IO.Path.GetDirectoryName(s.Path), dir = System.IO.Path.Combine(config, ContainerFolder(name));
            List<string> m;
            if (CurrentVersion(dir, out m) != null) throw new InvalidOperationException(name + " is in use.");
            if (CurrentVersion(s.Path, out m) == null) throw new InvalidOperationException(s.Name + " has no complete version.");
            BackUpFirst(saves, backups, now, "duplicate");
            string part = Stage(s, m, dir, name);
            if (Directory.Exists(dir)) MoveTree(dir, System.IO.Path.Combine(BackupPath(backups, now, "replaced-by-duplicate"), Rel(saves, new Slot { Path = dir })));
            Directory.Move(part, dir);
            return dir;
        }

        // Slot `s`'s current version (manifest strings `m`) written as container `name` beside `dir`, in `dir`.copying
        // (its blobs as they are; only larp's manifest names it); that folder, for the caller to rename in.
        static string Stage(Slot s, List<string> m, string dir, string name)
        {
            string part = dir + ".copying", v1 = System.IO.Path.Combine(part, "v1");
            if (Directory.Exists(part)) Directory.Delete(part, true);
            Directory.CreateDirectory(v1);
            foreach (string f in Directory.GetFiles(s.Version))
                if (System.IO.Path.GetFileName(f) != "manifest") File.Copy(f, System.IO.Path.Combine(v1, System.IO.Path.GetFileName(f)));
            m[0] = name;
            m[1] = name;
            File.WriteAllBytes(System.IO.Path.Combine(v1, "manifest"), ManifestBytes(m));
            return part;
        }

        // ---- copy slots from another folder ----

        // The saves folder in a folder the player picked (an older dilih-stable or larp-dilih folder, its data folder, a
        // backup, a save set's folder): the first of data\7952987A\saves, 7952987A\saves, saves and the folder itself that
        // holds a save slot; null: none.
        public static string FindIn(string dir)
        {
            if (string.IsNullOrEmpty(dir) || !Directory.Exists(dir)) return null;
            foreach (string c in new string[] { In(System.IO.Path.Combine(dir, "data")), In(dir), System.IO.Path.Combine(dir, "saves"), dir })
                if (Directory.Exists(c) && List(c).Exists(s => s.IsSlot)) return c;
            return null;
        }

        // Whether two folders are the same one.
        public static bool SameFolder(string a, string b)
        {
            return string.Equals(System.IO.Path.GetFullPath(a).TrimEnd('\\'), System.IO.Path.GetFullPath(b).TrimEnd('\\'), StringComparison.OrdinalIgnoreCase);
        }

        // The configuration folder copied slots go into (that of the saves there now; the game's own when none).
        public static string HomeConfig(string saves)
        {
            string user, config;
            Home(saves, out user, out config);
            return System.IO.Path.Combine(System.IO.Path.Combine(saves, user), config);
        }

        // Copy slots in: each slot of `picked` (from another saves folder) copied into the next free slot of `saves`, in
        // order (as Duplicate copies one), after a backup of all; the other folder is only read, nothing in `saves` is
        // replaced. Too few free slots, or a slot from `saves` itself: refused before anything changes. "<label> \u2192 slot <n>"
        // for each.
        public static List<string> CopyIn(string saves, List<Slot> picked, string backups, DateTime now)
        {
            if (picked.Count == 0) throw new InvalidOperationException("no slot was picked.");
            string config = HomeConfig(saves);
            List<string> free = FreeSlots(config);
            if (picked.Count > free.Count) throw new InvalidOperationException("only " + free.Count + " of the 15 slots are free: pick fewer, or delete or export some first.");
            List<List<string>> manifests = new List<List<string>>();
            foreach (Slot s in picked)
            {
                if (s.Path.StartsWith(saves.TrimEnd('\\') + "\\", StringComparison.OrdinalIgnoreCase)) throw new InvalidOperationException(s.Name + " is one of these saves already: Duplicate copies it.");
                List<string> m;
                if (CurrentVersion(s.Path, out m) == null) throw new InvalidOperationException(s.Name + " has no complete version.");
                manifests.Add(m);
            }
            BackUpFirst(saves, backups, now, "copy-in");
            List<string> done = new List<string>();
            for (int i = 0; i < picked.Count; i++)
            {
                string dir = System.IO.Path.Combine(config, ContainerFolder(free[i]));
                string part = Stage(picked[i], manifests[i], dir, free[i]);
                // A folder without a complete version (a cut-short write) is kept in a backup of its own, as Duplicate does.
                if (Directory.Exists(dir)) MoveTree(dir, System.IO.Path.Combine(BackupPath(backups, now, "replaced-by-copy-in"), Rel(saves, new Slot { Path = dir })));
                Directory.Move(part, dir);
                done.Add(picked[i].Shown + " \u2192 slot " + free[i].Substring(4));
            }
            return done;
        }

        // ---- import ----

        // What an import holds: each container's files by their path from the saves folder (<user>\<config>\<container>\
        // v<N>\file); Why: the reason it is refused (null: fine).
        public class Import
        {
            public string Why;
            public readonly Dictionary<string, byte[]> Files = new Dictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);
            public readonly List<string> Containers = new List<string>();
        }

        static readonly Regex Full = new Regex(@"^([0-9A-Fa-f]{16})\\([A-Za-z0-9%_-]+)\\([A-Za-z0-9%_-]{1,100}~[0-9a-f]{16})\\(v[1-9][0-9]{0,17})\\(manifest|[0-9]+)$");
        static readonly Regex Short = new Regex(@"^([A-Za-z0-9%_-]{1,100}~[0-9a-f]{16})\\(v[1-9][0-9]{0,17})\\(manifest|[0-9]+)$");

        // An import's files (from a zip or a folder) checked against the game's save layout: every file a container's
        // manifest or blob, each container's folder the name larp gives its manifest's name, every blob there, one version
        // each. A path may start with one folder more (the folder the files were in). `user`, `config`: where a container
        // without its user and configuration folders goes (those of the saves there now).
        public static Import Check(IEnumerable<KeyValuePair<string, byte[]>> files, string user, string config)
        {
            Import im = new Import();
            Dictionary<string, string> version = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (KeyValuePair<string, byte[]> f in files)
            {
                string rel = f.Key.Replace('/', '\\').Trim('\\'), container = null, v = null, file = null;
                for (int pass = 0; pass < 2 && container == null; pass++)
                {
                    Match m = Full.Match(rel), s = Short.Match(rel);
                    if (m.Success) { container = m.Groups[1].Value + "\\" + m.Groups[2].Value + "\\" + m.Groups[3].Value; v = m.Groups[4].Value; file = m.Groups[5].Value; }
                    else if (s.Success) { container = user + "\\" + config + "\\" + s.Groups[1].Value; v = s.Groups[2].Value; file = s.Groups[3].Value; }
                    else if (rel.IndexOf('\\') > 0) rel = rel.Substring(rel.IndexOf('\\') + 1);
                }
                if (container == null) { im.Why = "\"" + f.Key + "\" is not part of a save of the game (a save is a <slot>~<number> folder with v<N>\\manifest and its numbered files)."; return im; }
                string had;
                if (version.TryGetValue(container, out had) && had != v) { im.Why = "\"" + container + "\" has more than one version (" + had + ", " + v + "): export it from the launcher, which takes the current one."; return im; }
                version[container] = v;
                im.Files[container + "\\" + v + "\\" + file] = f.Value;
            }
            if (version.Count == 0) { im.Why = "There is no save in it."; return im; }
            foreach (KeyValuePair<string, string> c in version)
            {
                byte[] mf;
                if (!im.Files.TryGetValue(c.Key + "\\" + c.Value + "\\manifest", out mf)) { im.Why = "\"" + c.Key + "\" has no manifest: it is not a whole save."; return im; }
                List<string> names = Manifest(mf);
                if (names == null) { im.Why = "\"" + c.Key + "\"'s manifest is not a save manifest."; return im; }
                string folder = c.Key.Substring(c.Key.LastIndexOf('\\') + 1);
                if (!string.Equals(folder, ContainerFolder(names[0]), StringComparison.OrdinalIgnoreCase))
                { im.Why = "\"" + folder + "\" is not the folder the game's saves use for \"" + names[0] + "\" (" + ContainerFolder(names[0]) + "): the game would not see it."; return im; }
                int blobs = names.Count - 2, have = 0;
                foreach (string k in im.Files.Keys) if (k.StartsWith(c.Key + "\\" + c.Value + "\\", StringComparison.OrdinalIgnoreCase)) have++;
                for (int i = 0; i < blobs; i++)
                    if (!im.Files.ContainsKey(c.Key + "\\" + c.Value + "\\" + i.ToString(CultureInfo.InvariantCulture))) { im.Why = "\"" + c.Key + "\" lacks its file " + i + ": it is not a whole save."; return im; }
                if (have != blobs + 1) { im.Why = "\"" + c.Key + "\" has files its manifest does not name."; return im; }
                im.Containers.Add(c.Key);
            }
            return im;
        }

        // A zip's or a folder's files for Check (a folder: paths from the folder's parent, so the folder's own name is the
        // first part). Over 256 MB in all is refused (the game's quota).
        public static List<KeyValuePair<string, byte[]>> Read(string path)
        {
            List<KeyValuePair<string, byte[]>> files = new List<KeyValuePair<string, byte[]>>();
            long total = 0;
            if (Directory.Exists(path))
            {
                string top = path.TrimEnd('\\'), from = System.IO.Path.GetDirectoryName(top) ?? top;
                foreach (string f in AllFiles(top))
                {
                    total += new FileInfo(f).Length;
                    if (total > (256L << 20)) throw new InvalidDataException("over 256 MB: not a save.");
                    files.Add(new KeyValuePair<string, byte[]>(f.Substring(from.TrimEnd('\\').Length).TrimStart('\\'), File.ReadAllBytes(f)));
                }
                return files;
            }
            using (ZipArchive z = ZipFile.OpenRead(path))
                foreach (ZipArchiveEntry e in z.Entries)
                {
                    if (e.FullName.EndsWith("/")) continue;
                    total += e.Length;
                    if (total > (256L << 20)) throw new InvalidDataException("over 256 MB: not a save.");
                    using (Stream s = e.Open())
                    using (MemoryStream m = new MemoryStream()) { s.CopyTo(m); files.Add(new KeyValuePair<string, byte[]>(e.FullName, m.ToArray())); }
                }
            return files;
        }

        // Puts a checked import's containers in `saves`, after a backup of all; a container there already is moved into a
        // backup of its own. Each goes in as v1, written beside and renamed in.
        public static List<string> Put(string saves, Import im, string backups, DateTime now)
        {
            if (im.Why != null) throw new InvalidOperationException(im.Why);
            BackUpFirst(saves, backups, now, "import");
            List<string> put = new List<string>();
            foreach (string c in im.Containers)
            {
                string dir = System.IO.Path.Combine(saves, c), part = dir + ".importing", v1 = System.IO.Path.Combine(part, "v1");
                if (Directory.Exists(part)) Directory.Delete(part, true);
                Directory.CreateDirectory(v1);
                foreach (KeyValuePair<string, byte[]> f in im.Files)
                    if (f.Key.StartsWith(c + "\\", StringComparison.OrdinalIgnoreCase))
                        File.WriteAllBytes(System.IO.Path.Combine(v1, f.Key.Substring(f.Key.LastIndexOf('\\') + 1)), f.Value);
                if (Directory.Exists(dir)) MoveTree(dir, System.IO.Path.Combine(BackupPath(backups, now, "replaced-by-import"), c));
                Directory.Move(part, dir);
                put.Add(c);
            }
            return put;
        }

        // The user and configuration folders of the saves there now (where a bare container goes); the game's own when
        // there are none.
        public static void Home(string saves, out string user, out string config)
        {
            user = "0009000000000001"; config = "00000000-0000-0000-0000-00007952987a";
            foreach (Slot s in List(saves)) { user = s.User; config = s.Config; return; }
        }

        // ---- save sets ----

        public static string Bytes(long n) { return CarryOver.Bytes(n); }

        public static string SetName(string name) { return Regex.Replace((name ?? "").Trim(), @"[^A-Za-z0-9 _.-]", "").Trim().TrimEnd('.'); }

        // The sets there are (their folders under `sets`), `active` first.
        public static List<string> Sets(string sets, string active)
        {
            List<string> names = new List<string> { active };
            foreach (string d in Dirs(sets))
            {
                string n = System.IO.Path.GetFileName(d);
                if (!n.Equals(active, StringComparison.OrdinalIgnoreCase) && !n.EndsWith(".copying", StringComparison.Ordinal)) names.Add(n);
            }
            return names;
        }

        // A new set `name`: empty, or a copy of the saves now (copy). Its folder.
        public static string NewSet(string sets, string name, string saves, bool copy)
        {
            name = SetName(name);
            if (name.Length == 0) throw new InvalidOperationException("give the set a name (letters, digits, spaces, '-', '_', '.').");
            string dir = System.IO.Path.Combine(sets, name);
            if (Directory.Exists(dir)) throw new InvalidOperationException("there is a set named " + name + " already.");
            Directory.CreateDirectory(sets);
            string part = dir + ".copying";
            if (Directory.Exists(part)) Directory.Delete(part, true);
            if (copy && AllFiles(saves).Length > 0) Copy(saves, System.IO.Path.Combine(part, "saves"));
            else Directory.CreateDirectory(System.IO.Path.Combine(part, "saves"));
            Directory.Move(part, dir);
            return dir;
        }

        // Switch from set `active` to set `to`: a backup of the saves now first; then they move into the active set's
        // folder (sets\<active>\saves) and the chosen set's come in. Nothing is deleted. Returns the backup (null: none).
        public static string Switch(string saves, string sets, string active, string to, string backups, DateTime now)
        {
            if (string.Equals(active, to, StringComparison.OrdinalIgnoreCase)) throw new InvalidOperationException(to + " is the set in use.");
            if (!Directory.Exists(System.IO.Path.Combine(sets, to))) throw new InvalidOperationException("there is no set named " + to + ".");
            string from = System.IO.Path.Combine(System.IO.Path.Combine(sets, to), "saves");
            string keep = System.IO.Path.Combine(System.IO.Path.Combine(sets, active), "saves");
            int there = FileCount(keep);
            if (there > 0) throw new InvalidOperationException(keep + " has files: the set in use keeps its saves in the game's folder, so this one should be empty. Move it away first.");
            string backup = BackUpFirst(saves, backups, now, "switch");
            // Empty: deleted. Not listed (an error): moved aside, never deleted.
            if (Directory.Exists(keep))
            {
                if (there == 0) Directory.Delete(keep, true);
                else Directory.Move(keep, keep + "-aside-" + now.ToString("yyyyMMdd-HHmmss"));
            }
            if (Directory.Exists(saves)) MoveTree(saves, keep);
            else Directory.CreateDirectory(keep);
            if (Directory.Exists(from)) MoveTree(from, saves);
            else Directory.CreateDirectory(saves);
            return backup;
        }
    }
}
