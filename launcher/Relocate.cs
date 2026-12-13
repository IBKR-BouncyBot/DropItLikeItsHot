// The data and cache folders back in the install folder (owner 12-12: "data folder back in the install folder", as
// before 1.4). 1.4.0 kept them in the user folder (%LOCALAPPDATA%\dilih-stable\data and \cache); a player who has them
// there, and an install with none of its own yet (no saves in data\, no file in cache\), is asked once:
// - Move here: on the same drive a rename (instant); to another drive copied, the copy checked (file count and sizes),
//   then the old one deleted, only after the checked copy. What the install has there already is replaced when it is
//   only the package's (its settings.ini as packaged, an empty cache\); anything else (a settings.ini the player
//   changed) is moved aside into update\<name>-before-move-<date>\ first.
//   Only when it fits: the install's drive keeps 2 GB free after the copy. Short of space (under 25 GB left), Keep is
//   offered first and the question says why: a drive is never filled without a word.
// - Keep using AppData: Settings > Game & Folders' Data folder and Cache folder (data_dir, cache_dir) point at them.
// Closed without an answer: asked again at the next start; meanwhile runs use the user folder's (Settings.Default).
//
// Old program files of earlier versions and layouts (larp-launcher.exe, configure.cmd, series-x.cmd, bin\larp-v3.exe,
// ...) left by a new version unpacked over an older one are deleted, by a known list only (Tidy).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Windows.Forms;

namespace Larp
{
    static class Relocate
    {
        public const long LowBytes = 25L << 30;   // a drive "short of space" under this, after the move
        const long Margin = 2L << 30;             // room left after a copy
        public const string AskedKey = "install_folders";   // "moved" or "kept" once answered

        // One folder to bring back: data or cache, from the user folder (Old) into the install (New).
        public class Plan
        {
            public string Name, Old, New;
            public long Bytes, Free;
            public bool SameDrive, Low, Fits;
        }

        public static long Free(string path)
        {
            try { return new DriveInfo(Path.GetPathRoot(Path.GetFullPath(path))).AvailableFreeSpace; }
            catch (Exception) { return long.MaxValue; }
        }

        static bool AnyFile(string dir) { return Files(dir) == true; }

        // Whether `dir` has a file; null when that could not be read (1.4 review: never taken as "none" before a delete).
        public static bool? Files(string dir)
        {
            // foreach disposes the search (an open one keeps the folder from being moved).
            try { if (Directory.Exists(dir)) foreach (string f in Directory.EnumerateFiles(dir, "*", SearchOption.AllDirectories)) return true; return false; }
            catch (IOException ex) { Store.Warn("the files in " + dir + " could not be listed", ex); return null; }
            catch (UnauthorizedAccessException ex) { Store.Warn("the files in " + dir + " could not be listed", ex); return null; }
        }

        // Whether folder `dir` holds a `name` folder's own files: for data its saves (every install has the package's
        // settings.ini), for the cache any file.
        public static bool Has(string dir, string name) { return name == "data" ? CarryOver.HasSaves(dir) : AnyFile(dir); }

        // What of the user folder to bring into install `install` (empty: nothing to ask): data\ and cache\ the player has
        // not set elsewhere, with files in the user folder and none of the install's own.
        public static List<Plan> Back(Store s, string install, Func<string, long> free)
        {
            string why;
            return Back(s, install, free, out why);
        }

        // The same, with why there is nothing to ask (for the launcher's log; null when there is).
        public static List<Plan> Back(Store s, string install, Func<string, long> free, out string why)
        {
            List<Plan> l = new List<Plan>();
            List<string> skipped = new List<string>();
            why = null;
            if (s.Get(AskedKey, "").Length > 0) { why = "answered before (" + s.Get(AskedKey, "") + ")"; return l; }
            foreach (string name in new string[] { "data", "cache" })
            {
                if (s.Get(name + "_dir", "").Length > 0) { skipped.Add(name + ": a folder of its own is set (" + s.Get(name + "_dir", "") + ")"); continue; }
                string old = Path.Combine(Settings.UserDir(), name), here = Path.Combine(install, name);
                if (Saves.SameFolder(old, here)) { skipped.Add(name + ": the install is the user folder"); continue; }
                if (!AnyFile(old)) { skipped.Add(name + ": none in " + old); continue; }
                if (Has(here, name)) { skipped.Add(name + ": the install has its own (" + here + ")"); continue; }
                l.Add(new Plan { Name = name, Old = old, New = here, SameDrive = CarryOver.SameDrive(old, here), Bytes = CarryOver.Size(old) });
            }
            long need = 0, room = l.Count == 0 ? 0 : free(install);
            foreach (Plan p in l) if (!p.SameDrive) need += p.Bytes;
            foreach (Plan p in l) { p.Free = room; p.Fits = need == 0 || need + Margin < room; p.Low = need > 0 && room - need < LowBytes; }
            if (l.Count == 0) why = string.Join("; ", skipped.ToArray());
            return l;
        }

        // Keep using AppData: the Data and Cache folders set to the user folder's.
        public static void Keep(Store s, List<Plan> l)
        {
            foreach (Plan p in l) s.Set(p.Name + "_dir", p.Old);
            s.Set(AskedKey, "kept");
            s.Save();
        }

        // Plan `p` moved (see the top); throws on a failure or OperationCanceledException, with nothing lost: a copy cut
        // short is deleted and the old folder stays whole until its copy is checked. `now` names the set-aside folder.
        public static void Move(Plan p, DateTime now, Action<long> copied, Func<bool> cancelled)
        {
            string aside = Path.Combine(Path.Combine(Path.GetDirectoryName(p.New), "update"), p.Name + "-before-move-" + now.ToString("yyyyMMdd-HHmmss"));
            Action setAside = delegate
            {
                if (!Directory.Exists(p.New)) return;
                // Nothing of the player's there (no file, or only the package's own settings.ini): replaced, not kept. Not
                // readable: set aside like the player's.
                bool? any = Files(p.New);
                if (any == false || (any == true && OnlyPackaged(p.New))) { Directory.Delete(p.New, true); return; }
                Directory.CreateDirectory(Path.GetDirectoryName(aside));
                Directory.Move(p.New, aside);
            };
            Directory.CreateDirectory(Path.GetDirectoryName(p.New));
            if (p.SameDrive)
            {
                setAside();
                try { Directory.Move(p.Old, p.New); }
                catch (Exception) { if (Directory.Exists(aside) && !Directory.Exists(p.New)) Directory.Move(aside, p.New); throw; }
                copied(1);
                return;
            }
            string temp = p.New + ".moving";
            if (Directory.Exists(temp)) Directory.Delete(temp, true);   // ours, from a copy cut short
            try
            {
                CarryOver.CopyTree(p.Old, temp, copied, cancelled);
                string differs = Differs(p.Old, temp);
                if (differs != null) throw new IOException("the copy differs (" + differs + "): " + p.Old + " stays where it was");
            }
            catch (Exception)
            {
                try { Directory.Delete(temp, true); } catch (Exception ex) { Store.Warn("a temporary copy could not be deleted", ex); }
                throw;
            }
            setAside();
            Directory.Move(temp, p.New);
            Directory.Delete(p.Old, true);
        }

        // Whether every file under `dir` is a settings.ini equal to the package's (Seed.BuiltInIni; line ends aside).
        public static bool OnlyPackaged(string dir)
        {
            string package = Seed.BuiltInIni();
            if (string.IsNullOrEmpty(package)) return false;
            try
            {
                foreach (string f in Directory.GetFiles(dir, "*", SearchOption.AllDirectories))
                    if (!string.Equals(Path.GetFileName(f), "settings.ini", StringComparison.OrdinalIgnoreCase) || !CarryOver.SameText(File.ReadAllText(f), package)) return false;
                return true;
            }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
        }

        // Where two folders' files differ: their count, or a file missing or of other contents (null: none; 1.4 review:
        // compared byte for byte by their SHA-256, not by size, before the old folder is deleted).
        public static string Differs(string a, string b)
        {
            string[] x = Directory.GetFiles(a, "*", SearchOption.AllDirectories), y = Directory.GetFiles(b, "*", SearchOption.AllDirectories);
            if (x.Length != y.Length) return x.Length + " files against " + y.Length;
            foreach (string f in x)
            {
                string g = Path.Combine(b, f.Substring(a.Length).TrimStart('\\'));
                if (!Seed.SameFile(f, g)) return f.Substring(a.Length).TrimStart('\\');
            }
            return null;
        }

        static string Drive(string path) { return Path.GetPathRoot(Path.GetFullPath(path)).TrimEnd('\\'); }

        static string Gb(long n) { return string.Format("{0:0} GB", n / 1073741824.0); }

        // What the question says, and its buttons, for plans `l` into `install`.
        public static string Text(List<Plan> l, string install, out string[] buttons)
        {
            List<string> what = new List<string>();
            bool same = true;
            foreach (Plan p in l) { what.Add((p.Name == "data" ? "your saves and settings (data\\, " : "the shader cache (cache\\, ") + CarryOver.Bytes(p.Bytes) + ")"); same &= p.SameDrive; }
            Plan any = l[0];
            string text = "dilih-stable keeps its data\\ and cache\\ in its own folder again, as before 1.4: " + install + ". "
                + "Yours are still in " + Settings.UserDir() + " (from 1.4.0): " + string.Join(" and ", what.ToArray()) + ".\n\n"
                + "Move here: " + (same ? "same drive, instant." : "copied to " + Drive(install) + ", checked, then deleted in " + Settings.UserDir() + ".")
                + "\nKeep using AppData: Settings > Game & Folders' Data folder and Cache folder point at them; nothing moves.";
            if (!any.Fits) text += "\n\nThey do not fit on " + Drive(install) + " (" + Gb(any.Free) + " free): only Keep using AppData.";
            else if (any.Low) text += "\n\n" + Drive(install) + " would have under " + Gb(LowBytes) + " left (" + Gb(any.Free) + " free now), and the cache grows to several GB.";
            text += "\nNot now (or closing this window): nothing changes, and you are asked again at the next start.";
            buttons = !any.Fits ? new[] { "Keep using AppData", NotNow } : any.Low ? new[] { "Keep using AppData", "Move here", NotNow } : new[] { "Move here", "Keep using AppData", NotNow };
            return text;
        }

        // The question's third answer (1.4 test, owner 12-12: closing it was not clearly "later"): nothing changes, asked again.
        public const string NotNow = "Not now";

        // The start's question, if there is one; true: it was asked. `said` gets what happened when nothing moved, `moved`
        // when something did (a cache moved: the launcher's Carried, 1.4 review: not for Keep or larp running).
        public static bool Ask(IWin32Window owner, Store store, string install, Action<string> said, Action<string> moved)
        {
            string why;
            List<Plan> l = Back(store, install, Free, out why);
            if (l.Count == 0)
            {
                if (store.Get(AskedKey, "").Length == 0) Store.Note("data and cache: nothing to move into " + install + " (" + why + ")");
                return false;
            }
            string[] buttons;
            string text = Text(l, install, out buttons);
            Store.Note("data and cache: asked whether to move " + string.Join(" and ", l.ConvertAll(p => p.Old).ToArray()) + " into " + install);
            int answer = Larp.Ask.Choose(owner, "Your saves and shader cache", text, buttons);
            if (answer < 0 || answer >= buttons.Length || buttons[answer] == NotNow)
            {
                Store.Note("data and cache: " + (answer >= 0 && answer < buttons.Length ? "Not now" : "the question was closed (as Not now)") + "; asked again at the next start");
                return true;
            }
            if (buttons[answer] != "Keep using AppData" && CpuLevel.Running())
            {
                Larp.Ask.Tell(owner, "Your saves and shader cache", "larp is running: close the game first. You are asked again at the next start.");
                Store.Note("data and cache: not moved, larp was running; asked again at the next start");
                said("Not moved: larp is running.");
                return true;
            }
            if (buttons[answer] == "Keep using AppData")
            {
                Keep(store, l);
                string kept = "Data and cache stay in " + Settings.UserDir() + " (Settings > Game & Folders).";
                Store.Note(kept);
                said(kept);
                return true;
            }
            long total = 0;
            foreach (Plan p in l) total += p.SameDrive ? 1 : p.Bytes;
            DateTime now = DateTime.Now;
            bool any = false;
            string error = CarryOver.Progress(owner, "Moving data and cache", Math.Max(1, total), delegate(Action<string> step, Action<long> add, Func<bool> cancelled)
            {
                foreach (Plan p in l)
                {
                    step((p.SameDrive ? "Moving " : "Copying ") + p.Name + "\\ to " + p.New + (p.SameDrive ? "..." : " (" + CarryOver.Bytes(p.Bytes) + ")..."));
                    Move(p, now, add, cancelled);
                    any = true;
                }
            });
            if (error == null) { store.Set(AskedKey, "moved"); store.Save(); }
            string line = error == null ? "Data and cache moved to " + install + "." : error == "cancelled" ? "Moving was cancelled: what was not moved stays in " + Settings.UserDir() + " for now."
                : "Not everything could be moved (" + error + "): what was not moved stays in " + Settings.UserDir() + " for now.";
            Store.Note(line);
            if (any) moved(line); else said(line);
            return true;
        }

        // Program files of older versions and layouts that a new version unpacked over an older one leaves (none is
        // read or started any more), relative to the install: deleted (owner 12-12: no old files kept on the PC). Only
        // these names, only in the install; never the player's own files (1.3's options.ini and controls.ini stay where
        // they are, untouched).
        public static readonly string[] OldFiles = { "larp-launcher.exe", "configure.cmd", "series-x.cmd", "series-s.cmd", "HOW-TO-PLAY.txt",
            @"bin\launch.ps1", @"bin\configure.ps1" };
        // Deleted too when bin\ has the 1.4 one: the top-level copies before 1.4.
        static readonly string[] MovedToBin = { "BUILD.txt", "SOURCE-OFFER.txt", "licenses" };
        // 1.4.0's name for the AVX2 build, deleted when bin\ has larp-avx2.exe (CpuLevel never starts it).
        static readonly string OldAvx = @"bin\" + CpuLevel.OldAvxName;

        // The old program files deleted when this is a 1.4 install (bin\BUILD.txt) run from its own launcher, each one
        // a line in launcher.log; what was deleted (empty: nothing). Also what 1.4.0's launcher moved into
        // update\old-files-<date>\ instead (the same names there; a folder left with only the player's options.ini or
        // controls.ini stays), and Update to X.Y's update\before-<version>\ (program files only).
        public static List<string> Tidy(string install, string launcher, DateTime now)
        {
            List<string> gone = new List<string>();
            if (!File.Exists(Path.Combine(install, @"bin\BUILD.txt"))) return gone;
            List<string> names = new List<string>(OldFiles);
            foreach (string n in MovedToBin) if (File.Exists(Path.Combine(install, @"bin\" + n)) || Directory.Exists(Path.Combine(install, @"bin\" + n))) names.Add(n);
            if (File.Exists(Path.Combine(install, @"bin\" + CpuLevel.AvxName))) names.Add(OldAvx);
            List<string> places = new List<string> { install };
            string update = Path.Combine(install, "update");
            try { if (Directory.Exists(update)) places.AddRange(Directory.GetDirectories(update, "old-files-*")); }
            catch (IOException ex) { Store.Warn("update\\old-files-* could not be listed", ex); }
            catch (UnauthorizedAccessException ex) { Store.Warn("update\\old-files-* could not be listed", ex); }
            foreach (string place in places)
            {
                foreach (string n in names)
                {
                    string at = Path.Combine(place, n);
                    if (launcher != null && string.Equals(Path.GetFullPath(at), Path.GetFullPath(launcher), StringComparison.OrdinalIgnoreCase)) continue;
                    try
                    {
                        string said = place == install ? n : Path.Combine(place.Substring(install.TrimEnd('\\').Length + 1), n);
                        if (File.Exists(at)) { File.Delete(at); gone.Add(said); Store.Note("deleted an old program file: " + at); }
                        else if (Directory.Exists(at)) { Directory.Delete(at, true); gone.Add(said + "\\"); Store.Note("deleted an old program folder: " + at); }
                    }
                    catch (IOException ex) { Store.Warn("an old program file could not be deleted", ex); }
                    catch (UnauthorizedAccessException ex) { Store.Warn("an old program file could not be deleted", ex); }
                }
                if (place != install) DeleteEmpty(place);
            }
            // Update to X.Y's update\before-<version>\: only program files it replaced (Updates.Keep never moves the
            // player's); what was still in use when it finished (the launcher that ran) goes now.
            string[] befores = new string[0];
            try { if (Directory.Exists(update)) befores = Directory.GetDirectories(update, "before-*"); }
            catch (IOException ex) { Store.Warn("update\\before-* could not be listed", ex); }
            catch (UnauthorizedAccessException ex) { Store.Warn("update\\before-* could not be listed", ex); }
            foreach (string b in befores)
                if (Updates.Clear(b)) { gone.Add(b.Substring(install.TrimEnd('\\').Length + 1) + "\\"); Store.Note("deleted an older version's replaced program files: " + b); }
            if (Directory.Exists(update)) DeleteEmpty(update);
            return gone;
        }

        // `dir` and its folders deleted where empty (no file anywhere under them).
        static void DeleteEmpty(string dir)
        {
            try
            {
                foreach (string d in Directory.GetDirectories(dir)) DeleteEmpty(d);
                if (Directory.GetFileSystemEntries(dir).Length == 0) Directory.Delete(dir);
            }
            catch (IOException ex) { Store.Warn("an empty folder could not be deleted", ex); }
            catch (UnauthorizedAccessException ex) { Store.Warn("an empty folder could not be deleted", ex); }
        }
    }
}
