// The cache out of the install folder (1.4): %LOCALAPPDATA%\dilih-stable\cache is every version's, so an update starts
// with the compiled pipelines of the version before. An install that still has a cache\ of its own (an older version's
// unpacked over, or one kept there) is asked once a start, until it is answered:
// - Move it: on the same drive a rename (instant); to another drive copied, the copy checked (file count and sizes),
//   then the old one deleted. Into a user cache that has files already, only what it lacks is moved in.
// - Keep it here: the Cache folder (cache_dir, Settings > Game & Folders) points at it. Offered first when the user
//   folder's drive has under 25 GB free; the only answer when the cache would not fit there.
// - Not now: runs keep using it where it is (Settings.CacheDefault) and the question comes again at the next start.
// A new install on another drive than the user folder, with that drive short of space and no cache yet, is asked once
// whether to keep the cache beside the install instead. C: is never filled without a word.
//
// Old files of the layout before 1.4 (larp-launcher.exe, configure.cmd, series-x.cmd, ...) left by a new version
// unpacked over an older one are moved into update\old-files-<date>\ (Tidy): nothing is deleted.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Windows.Forms;

namespace Larp
{
    static class Relocate
    {
        public const long LowBytes = 25L << 30;   // the user folder's drive "short of space" under this
        const long Margin = 2L << 30;             // room left after a copy
        public const string AskedKey = "cache_place_asked";

        public class Plan
        {
            public string Old, New;
            public long Bytes, Free;
            public bool SameDrive, Low, Fits;
        }

        public static long Free(string path)
        {
            try { return new DriveInfo(Path.GetPathRoot(Path.GetFullPath(path))).AvailableFreeSpace; }
            catch (Exception) { return long.MaxValue; }
        }

        static bool AnyFile(string dir)
        {
            try { return Directory.Exists(dir) && Directory.EnumerateFiles(dir, "*", SearchOption.AllDirectories).GetEnumerator().MoveNext(); }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
        }

        // The install's own cache\ to move into the user folder (null: a Cache folder is set, or the install has none).
        public static Plan Find(Store s, string install, Func<string, long> free)
        {
            if (s.Get("cache_dir", "").Length > 0) return null;
            string old = Path.Combine(install, "cache");
            if (!AnyFile(old)) return null;
            Plan p = new Plan { Old = old, New = Path.Combine(Settings.UserDir(), "cache") };
            p.SameDrive = CarryOver.SameDrive(old, p.New);
            p.Bytes = CarryOver.Size(old);
            p.Free = free(p.New);
            p.Low = !p.SameDrive && p.Free < LowBytes;
            p.Fits = p.SameDrive || p.Bytes + Margin < p.Free;
            return p;
        }

        // Keep it here: the Cache folder set to it.
        public static void Keep(Store s, Plan p) { s.Set("cache_dir", p.Old); s.Save(); }

        // The cache moved (see the top); throws on a failure or OperationCanceledException, with nothing lost: a copy cut
        // short is deleted and the old cache stays whole until its copy is checked.
        public static void Move(Plan p, Action<long> copied, Func<bool> cancelled)
        {
            if (Directory.Exists(p.New) && !AnyFile(p.New)) Directory.Delete(p.New, true);
            Directory.CreateDirectory(Path.GetDirectoryName(p.New));
            if (!Directory.Exists(p.New))
            {
                if (p.SameDrive) { Directory.Move(p.Old, p.New); return; }
                string temp = p.New + ".moving";
                if (Directory.Exists(temp)) Directory.Delete(temp, true);   // ours, from a copy cut short
                try
                {
                    CarryOver.CopyTree(p.Old, temp, copied, cancelled);
                    string differs = Differs(p.Old, temp);
                    if (differs != null) throw new IOException("the copy differs (" + differs + "): the cache stays where it was");
                }
                catch (Exception)
                {
                    try { Directory.Delete(temp, true); } catch (Exception) { }
                    throw;
                }
                Directory.Move(temp, p.New);
                Directory.Delete(p.Old, true);
                return;
            }
            // Into a user cache with files: what it lacks, file by file; the rest of the old cache (what both have) goes.
            foreach (string f in Directory.GetFiles(p.Old, "*", SearchOption.AllDirectories))
            {
                if (cancelled()) throw new OperationCanceledException();
                string dest = Path.Combine(p.New, f.Substring(p.Old.Length).TrimStart('\\'));
                if (File.Exists(dest)) continue;
                Directory.CreateDirectory(Path.GetDirectoryName(dest));
                long n = new FileInfo(f).Length;
                if (p.SameDrive) File.Move(f, dest);
                else
                {
                    string temp = dest + ".moving";
                    if (File.Exists(temp)) File.Delete(temp);
                    File.Copy(f, temp);
                    if (new FileInfo(temp).Length != n) { File.Delete(temp); throw new IOException("the copy of " + f + " differs: the rest of the cache stays where it was"); }
                    File.Move(temp, dest);
                    File.Delete(f);
                }
                copied(n);
            }
            Directory.Delete(p.Old, true);
        }

        // Where two folders' files differ: their count, or a file missing or of another size (null: none).
        public static string Differs(string a, string b)
        {
            string[] x = Directory.GetFiles(a, "*", SearchOption.AllDirectories), y = Directory.GetFiles(b, "*", SearchOption.AllDirectories);
            if (x.Length != y.Length) return x.Length + " files against " + y.Length;
            foreach (string f in x)
            {
                string g = Path.Combine(b, f.Substring(a.Length).TrimStart('\\'));
                if (!File.Exists(g) || new FileInfo(g).Length != new FileInfo(f).Length) return f.Substring(a.Length).TrimStart('\\');
            }
            return null;
        }

        // A new install whose drive is not the user folder's, that drive short of space and no cache yet: the cache folder
        // to offer beside the install (null: nothing to offer, or asked before).
        public static string Offer(Store s, string install, Func<string, long> free)
        {
            if (s.Get(AskedKey, "") == "1" || s.Get("cache_dir", "").Length > 0) return null;
            string user = Path.Combine(Settings.UserDir(), "cache");
            if (AnyFile(user) || CarryOver.SameDrive(install, user) || free(user) >= LowBytes) return null;
            return Path.Combine(install, "cache");
        }

        static string Drive(string path) { return Path.GetPathRoot(Path.GetFullPath(path)).TrimEnd('\\'); }

        static string Gb(long n) { return string.Format("{0:0} GB", n / 1073741824.0); }

        // The first start's question about the cache, if there is one; true: one was asked. `done` gets what happened.
        public static bool FirstStart(IWin32Window owner, Store store, string install, Action<string> done)
        {
            Plan p = Find(store, install, Free);
            if (p != null)
            {
                if (CpuLevel.Running()) return false;
                string to = Drive(p.New), here = Drive(p.Old);
                string text = "From 1.4 on, dilih-stable keeps the shader cache in " + p.New + ", shared by every version, so an update starts fast. "
                    + "This folder's cache\\ (" + CarryOver.Bytes(p.Bytes) + ") can move there: "
                    + (p.SameDrive ? "same drive, instant." : "it is copied to " + to + " and deleted here once the copy is checked.");
                if (!p.Fits) text += "\n\nIt does not fit on " + to + " (" + Gb(p.Free) + " free). Keep it here: Settings > Game & Folders > Cache folder points at it.";
                else if (p.Low) text += "\n\n" + to + " has only " + Gb(p.Free) + " free, and the cache grows to several GB. Keeping it here on " + here + " sets Settings > Game & Folders > Cache folder to it.";
                string[] buttons = !p.Fits ? new[] { "Keep it here", "Not now" } : p.Low ? new[] { "Keep it here", "Move it", "Not now" } : new[] { "Move it", "Keep it here", "Not now" };
                int answer = Ask.Choose(owner, "Your shader cache", text, buttons);
                string picked = answer < 0 ? "Not now" : buttons[answer];
                if (picked == "Keep it here") { Keep(store, p); Store.Note("cache kept in " + p.Old + " (cache_dir)"); done("The cache stays in " + p.Old + " (Settings > Game & Folders > Cache folder)."); }
                else if (picked == "Move it")
                {
                    string error = CarryOver.Progress(owner, "Moving the cache", p.SameDrive ? 1 : p.Bytes, delegate(Action<string> step, Action<long> add, Func<bool> cancelled)
                    {
                        step(p.SameDrive ? "Moving cache\\..." : "Copying cache\\ to " + to + " (" + CarryOver.Bytes(p.Bytes) + ")...");
                        Move(p, add, cancelled);
                    });
                    string said = error == null ? "The cache moved to " + p.New + "." : error == "cancelled" ? "Moving the cache was cancelled: it stays in " + p.Old + " for now." : "The cache could not be moved (" + error + "): it stays in " + p.Old + " for now.";
                    Store.Note(said);
                    done(said);
                }
                return true;
            }
            string offer = Offer(store, install, Free);
            if (offer == null) return false;
            store.Set(AskedKey, "1");
            store.Save();
            string user = Path.Combine(Settings.UserDir(), "cache");
            int a = Ask.Choose(owner, "Your shader cache", "dilih-stable keeps its shader cache in " + user + ", which grows to several GB. " + Drive(user) + " has only "
                + Gb(Free(user)) + " free. Keep the cache beside dilih-stable on " + Drive(install) + " instead (" + offer + ")? Settings > Game & Folders > Cache folder changes it later.",
                "Keep it on " + Drive(install), "Use " + Drive(user));
            if (a == 0)
            {
                Directory.CreateDirectory(offer);
                store.Set("cache_dir", offer);
                store.Save();
                Store.Note("cache put in " + offer + " (cache_dir): " + Drive(user) + " short of space");
                done("The cache goes to " + offer + ".");
            }
            return true;
        }

        // Files of the layout before 1.4 that a new version unpacked over an older one leaves (none of them is read any
        // more), relative to the install.
        public static readonly string[] OldFiles = { "larp-launcher.exe", "configure.cmd", "series-x.cmd", "series-s.cmd", "options.ini", "controls.ini",
            "HOW-TO-PLAY.txt", @"bin\launch.ps1", @"bin\configure.ps1", @"bin\controls.ini" };
        // Moved too when bin\ has the 1.4 one.
        static readonly string[] MovedToBin = { "BUILD.txt", "SOURCE-OFFER.txt", "licenses" };

        // The old files moved into update\old-files-<date>\ when this is a 1.4 install (bin\BUILD.txt) run from its own
        // launcher; what was moved (empty: nothing).
        public static List<string> Tidy(string install, string launcher, DateTime now)
        {
            List<string> moved = new List<string>();
            if (!File.Exists(Path.Combine(install, @"bin\BUILD.txt"))) return moved;
            string to = Path.Combine(install, @"update\old-files-" + now.ToString("yyyyMMdd-HHmm"));
            List<string> names = new List<string>(OldFiles);
            foreach (string n in MovedToBin) if (File.Exists(Path.Combine(install, @"bin\" + n)) || Directory.Exists(Path.Combine(install, @"bin\" + n))) names.Add(n);
            foreach (string n in names)
            {
                string from = Path.Combine(install, n), dest = Path.Combine(to, n);
                if (launcher != null && string.Equals(Path.GetFullPath(from), Path.GetFullPath(launcher), StringComparison.OrdinalIgnoreCase)) continue;
                try
                {
                    if (File.Exists(from)) { Directory.CreateDirectory(Path.GetDirectoryName(dest)); File.Move(from, dest); moved.Add(n); }
                    else if (Directory.Exists(from)) { Directory.CreateDirectory(Path.GetDirectoryName(dest)); Directory.Move(from, dest); moved.Add(n + "\\"); }
                }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
            return moved;
        }
    }
}
