// Bringing a player's things over from an older dilih-stable or larp-dilih folder after an update (owner 2026-12-07:
// "a button so its easier for users to carry over to new updates"). The saves, settings.ini and the cache are the
// install's own again (data\ and cache\ beside its launcher, owner 12-12; 1.4.0 kept them in %LOCALAPPDATA%\dilih-stable,
// which Relocate brings back), so a new version's folder starts without them; the launcher's own settings stay in
// %LOCALAPPDATA%\dilih-stable\launcher. From an older folder:
// - its saves and settings, only when this install's data folder has no saves yet (Seed.Data: copied and checked,
//   nothing overwritten but the settings.ini, which the old folder's replaces: kept as a .before-carry-over copy);
// - its cache, every part this cache lacks (CacheParts, from Nipeno's launcher 1.3.4 PR): translated shaders,
//   compiled pipelines, the pipeline lists, dstorage\, images\ and anything a newer larp adds; moved on the same drive,
//   else copied (left out by default when the drive is short of space);
// - its keys (bin\bindings.ini, copied: the old version keeps working) and VISE's own files. Translated shaders are reused when
//   the translator's key matches (larp-gpu shader_cache); otherwise larp translates again and `larp clean-cache`
//   deletes the old set. The next Prepare that Play starts makes what you use first (Prepare.UsedFirst).
// Nothing in the old folder is deleted, and a game folder or this folder itself is refused as the source.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    static class CarryOver
    {
        public const string AskKey = "carry_over_ask";   // "never": the first-start question is not asked again

        // This install's folder: where larp.exe's runs keep data\ and cache\ (the folder above bin\).
        public static string Here()
        {
            string larp = Settings.LarpExe();
            return larp != null ? Settings.Root(larp) : Path.GetDirectoryName(Application.ExecutablePath);
        }

        static string Full(string dir) { return Path.GetFullPath(dir).TrimEnd('\\', '/'); }

        public static bool IsInstall(string dir)
        {
            foreach (string name in Updates.LauncherNames) if (File.Exists(Path.Combine(dir, name))) return true;
            return File.Exists(Path.Combine(dir, @"bin\larp.exe"));
        }

        // Why `source` cannot be brought over into `here` (null: it can).
        public static string Refuse(string source, string here)
        {
            if (string.IsNullOrEmpty(source) || !Directory.Exists(source)) return "That folder is not there.";
            if (string.Equals(Full(source), Full(here), StringComparison.OrdinalIgnoreCase)) return "That is this version's own folder.";
            foreach (string f in new string[] { "shaders.rpf", "game.exe", "game_scarlett_master.exe" })
                if (File.Exists(Path.Combine(source, f))) return "That is the game's folder, not a dilih-stable or larp-dilih folder: nothing is taken from it.";
            if (!IsInstall(source)) return "No dilih-stable in that folder (no dilih-stable.exe, larp-launcher.exe or bin\\larp.exe).";
            if (!Directory.Exists(Path.Combine(source, "data")) && !Directory.Exists(Path.Combine(source, "cache")) && !File.Exists(Path.Combine(source, Keys)))
                return "That folder has no data\\, cache\\ or bin\\bindings.ini to bring over (1.4.0 kept its saves and cache in %LOCALAPPDATA%\\dilih-stable: the start's question brings those here).";
            return null;
        }

        // What of a cache folder is brought over (CachePart), from Nipeno's launcher 1.3.4 PR:
        // - shaders\: yes. Translated shaders, reused when the translator's key matches; otherwise larp makes a set of its
        //   own and its clean-up (prune.rs, `larp clean-cache`) deletes the old one by its key.
        // - pipelines\: yes, but for Diagnostics. Compiled pipelines (blobs-*: by card, driver and D3D12 runtime), the
        //   pipeline lists (created-*.bin, used-/quad-pipelines.txt, chunk-*.txt, precompiled.txt, precompile-times.txt,
        //   lists-key.txt: keyed by the game's shaders and state, not by larp's translator) and the texture places.
        // - dstorage\: yes. Decoded game data; another decoder's identity empties its files (dstorage store.rs).
        // - images\: yes. The prepared copy of the game's program, by the game's hash (larp-loader write_if_changed).
        // - anything else, at the top or in pipelines\: yes, so a part a newer larp adds is not lost; but a carry's own
        //   leftovers: a half copy (<name>.carrying) and the backups (<name>.before-carry-over-<time>).
        public static readonly string[] Diagnostics = { "chunk-asks.tsv", "chunk-slow.tsv", "chunk-timeline.tsv", "chunk-usage.tsv", "chunk-probe.csv",
            "tex-drops.tsv", "tex-links.tsv" };

        public static bool CachePart(string rel)
        {
            string[] p = rel.Replace('/', '\\').Trim('\\').ToLowerInvariant().Split('\\');
            if (p[0] == "pipelines") return p.Length >= 2 && p[1].Length > 0 && Array.IndexOf(Diagnostics, p[1]) < 0 && !Leftover(p[1]);
            if (p[0] == "shaders") return p.Length >= 2 && p[1].Length > 0 && !Leftover(p[1]);
            return p[0].Length > 0 && !Leftover(p[0]);
        }

        // A carry's own leftovers (Carry, Backup): never brought over themselves.
        static bool Leftover(string name)
        {
            return name.EndsWith(".carrying", StringComparison.Ordinal) || name.Contains(".before-carry-over-");
        }

        // The parts of `cache` brought over (CachePart), as paths in it: its folders and files (pipelines\ and shaders\ by
        // their own folders and files: the user cache, shared by every version since 1.4, has both already), sorted.
        public static List<string> CacheParts(string cache)
        {
            List<string> parts = new List<string>();
            try
            {
                if (!Directory.Exists(cache)) return parts;
                foreach (string d in Directory.GetDirectories(cache))
                {
                    string name = Path.GetFileName(d);
                    if (name.ToLowerInvariant() == "pipelines" || name.ToLowerInvariant() == "shaders")
                    {
                        foreach (string e in Directory.GetFileSystemEntries(d))
                            if (CachePart(name + "\\" + Path.GetFileName(e))) parts.Add(name + "\\" + Path.GetFileName(e));
                    }
                    else if (CachePart(name)) parts.Add(name);
                }
                foreach (string f in Directory.GetFiles(cache))
                    if (CachePart(Path.GetFileName(f))) parts.Add(Path.GetFileName(f));
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            parts.Sort(StringComparer.OrdinalIgnoreCase);
            return parts;
        }

        // The parts of `cache` that `to` (the user cache) lacks: nothing there is replaced.
        public static List<string> Missing(string cache, string to)
        {
            return CacheParts(cache).FindAll(p => !File.Exists(Path.Combine(to, p)) && !Directory.Exists(Path.Combine(to, p)));
        }

        // Any file in a title's saves folder (data\<title id>\saves\...).
        public static bool HasSaves(string data)
        {
            try
            {
                foreach (string title in Directory.GetDirectories(data))
                {
                    string saves = Path.Combine(title, "saves");
                    if (Directory.Exists(saves) && Directory.GetFiles(saves, "*", SearchOption.AllDirectories).Length > 0) return true;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return false;
        }

        // When a folder's larp was built: its launcher's or larp.exe's time (unpacking keeps the zip's times).
        static DateTime Built(string dir)
        {
            DateTime t = DateTime.MinValue;
            foreach (string f in new string[] { "dilih-stable.exe", "larp-launcher.exe", @"bin\larp.exe" })
            {
                string p = Path.Combine(dir, f);
                if (File.Exists(p) && File.GetLastWriteTimeUtc(p) > t) t = File.GetLastWriteTimeUtc(p);
            }
            return t;
        }

        static string[] Dirs(string dir)
        {
            try { return Directory.GetDirectories(dir); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return new string[0];
        }

        // Where an older dilih-stable folder may be: beside `here`, and one level inside each folder beside it. A release
        // is often unpacked into a folder of its own (Downloads\Larp-dilih-1.2.4.1\larp-dilih-c02ab34dc\ beside
        // Downloads\Larp-dilih-1.3\larp-dilih-...\; players reported the bring-over finding nothing): when `here` is
        // the only dilih-stable in its folder, the folders beside that folder are looked in too.
        static List<string> Around(string here)
        {
            List<string> found = new List<string>();
            string parent = Path.GetDirectoryName(Full(here));
            if (parent == null) return found;
            foreach (string dir in Dirs(parent))
            {
                found.Add(dir);
                found.AddRange(Dirs(dir));
            }
            string grand = Path.GetDirectoryName(parent);
            bool alone = found.TrueForAll(d => string.Equals(Full(d), Full(here), StringComparison.OrdinalIgnoreCase) || !IsInstall(d));
            if (grand != null && alone)
                foreach (string dir in Dirs(grand))
                    if (!string.Equals(Full(dir), Full(parent), StringComparison.OrdinalIgnoreCase)) found.AddRange(Dirs(dir));
            return found;
        }

        // A picked folder that is no dilih-stable folder itself but holds one (the folder a release was unpacked into):
        // the newest one in it; else the folder as it is.
        public static string Resolve(string dir)
        {
            if (string.IsNullOrEmpty(dir) || !Directory.Exists(dir) || IsInstall(dir)) return dir;
            string best = null;
            foreach (string sub in Dirs(dir))
                if (IsInstall(sub) && (best == null || Built(sub) > Built(best))) best = sub;
            return best ?? dir;
        }

        // The newest other dilih-stable folder near `here` ([`Around`]) with a data\ folder (with saves in it if `saves`);
        // null: none.
        public static string Newest(string here, bool saves)
        {
            string best = null;
            foreach (string dir in Around(here))
            {
                string data = Path.Combine(dir, "data");
                if (Refuse(dir, here) != null || !Directory.Exists(data) || (saves && !HasSaves(data))) continue;
                if (best == null || Built(dir) > Built(best)) best = dir;
            }
            return best;
        }

        // "1.2.3 (dilih-stable-1a2b3c4)": its launcher's version and BUILD.txt's package name.
        public static string Version(string dir)
        {
            string v = "", exe = Array.Find(Updates.LauncherNames, n => File.Exists(Path.Combine(dir, n))), build = Path.Combine(dir, @"bin\BUILD.txt");
            exe = exe == null ? "" : Path.Combine(dir, exe);
            if (!File.Exists(build)) build = Path.Combine(dir, "BUILD.txt");
            try
            {
                if (exe.Length > 0 && File.Exists(exe))
                {
                    string[] parts = (FileVersionInfo.GetVersionInfo(exe).FileVersion ?? "").Split('.');
                    if (parts.Length >= 3) v = parts[0] + "." + parts[1] + "." + parts[2];
                }
                if (File.Exists(build))
                {
                    string[] lines = File.ReadAllLines(build), words = (lines.Length > 0 ? lines[0] : "").Split(' ');
                    string name = words[words.Length - 1];
                    if (name.StartsWith("dilih-stable") || name.StartsWith("larp-dilih")) v = v.Length > 0 ? v + " (" + name + ")" : name;
                }
            }
            catch (Exception) { }
            return v.Length > 0 ? v : "(version not known)";
        }

        public static long Size(string path)
        {
            long n = 0;
            try
            {
                if (File.Exists(path)) return new FileInfo(path).Length;
                if (!Directory.Exists(path)) return 0;
                foreach (string f in Directory.GetFiles(path, "*", SearchOption.AllDirectories)) n += new FileInfo(f).Length;
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return n;
        }

        public static string Bytes(long n)
        {
            return n >= 1L << 30 ? string.Format("{0:0.0} GB", n / 1073741824.0) : n >= 1L << 20 ? string.Format("{0:0} MB", n / 1048576.0) : string.Format("{0:0} KB", Math.Ceiling(n / 1024.0));
        }

        // A folder moves (a rename, instant) only on its own drive; to another it is copied.
        public static bool SameDrive(string a, string b)
        {
            return string.Equals(Path.GetPathRoot(Path.GetFullPath(a)), Path.GetPathRoot(Path.GetFullPath(b)), StringComparison.OrdinalIgnoreCase);
        }

        // The keys: bindings.ini beside larp.exe (1.4's mouse and keyboard). 1.3's controls.ini is not read any more.
        public const string Keys = "bin\\bindings.ini";

        // The old bindings.ini is the player's own of 1.4's kind (it binds actions by name, INPUT_ lines; 1.3's simple
        // layout did not) and differs from the one here, or there is none here.
        public static bool BindingsDiffer(string old, string here)
        {
            if (!File.Exists(old)) return false;
            Func<string, string> text = f => File.ReadAllText(f).Replace("\r\n", "\n").Trim();
            if (!text(old).Contains("INPUT_")) return false;
            if (!File.Exists(here)) return true;
            return text(old) != text(here);
        }

        // VISE's own plugins (the bundle's); any other .asi in plugins\ is the player's.
        public static readonly string[] VisePlugins = { "vise-luau.asi", "vise-menu.asi", "vise-mnk.asi", "vise-vfs.asi", "hello.asi" };

        // What of an older folder's bin\vise\ (`old`, VISE installed by hand or by the button) is the player's and is
        // brought into this one's (`here`; VISE is downloaded by Install, not in the package), paths from bin\vise\: scripts (.luau, .lua) and mods\ files
        // this one lacks, plugins that are not VISE's own (missing here, enabled or in disabled\) with the plugins' own
        // settings (plugins\*.ini, *.json), and vise.ini when it differs (this one's kept as a .before-carry-over copy).
        public static List<string> ViseFiles(string old, string here)
        {
            List<string> found = new List<string>();
            if (!Directory.Exists(old)) return found;
            foreach (string f in Directory.GetFiles(old, "*", SearchOption.AllDirectories))
            {
                string rel = f.Substring(old.Length).TrimStart('\\'), low = rel.ToLowerInvariant(), name = Path.GetFileName(low), ext = Path.GetExtension(low);
                string[] parts = low.Split('\\');
                bool take;
                if (low == "vise.ini") take = !File.Exists(Path.Combine(here, rel)) || File.ReadAllText(f) != File.ReadAllText(Path.Combine(here, rel));
                else if (parts[0] == "scripts") take = (ext == ".luau" || ext == ".lua") && !File.Exists(Path.Combine(here, rel));
                else if (parts[0] == "mods") take = !File.Exists(Path.Combine(here, rel));
                else if (parts[0] == "plugins" && ext == ".asi" && (parts.Length == 2 || (parts.Length == 3 && parts[1] == "disabled")))
                    take = Array.IndexOf(VisePlugins, name) < 0 && !File.Exists(Path.Combine(here, @"plugins\" + name)) && !File.Exists(Path.Combine(here, @"plugins\disabled\" + name));
                else if (parts[0] == "plugins" && parts.Length == 2 && (ext == ".ini" || ext == ".json")) take = !File.Exists(Path.Combine(here, rel));
                else take = false;
                if (take) found.Add(rel);
            }
            found.Sort(StringComparer.OrdinalIgnoreCase);
            return found;
        }

        // `path`.before-carry-over-<yyyyMMdd-HHmm>, with -2, -3 ... when that is taken.
        public static string BackupName(string path, DateTime now)
        {
            string name = path.TrimEnd('\\', '/') + ".before-carry-over-" + now.ToString("yyyyMMdd-HHmm"), at = name;
            for (int n = 2; File.Exists(at) || Directory.Exists(at); n++) at = name + "-" + n;
            return at;
        }

        // Whether two texts are the same but for line ends and a byte-order mark.
        public static bool SameText(string a, string b)
        {
            Func<string, string> norm = s => (s ?? "").TrimStart('\uFEFF').Replace("\r\n", "\n").Trim();
            return norm(a) == norm(b);
        }

        // Whether file `path` is a package's own as shipped: settings.ini as Seed.BuiltInIni, bindings.ini as either
        // built-in layout. Such a file is replaced without a copy kept (owner 12-12: no old files kept; only the
        // player's own get a .before-carry-over copy).
        public static bool Packaged(string path)
        {
            string name = Path.GetFileName(path).ToLowerInvariant(), text;
            try { text = File.ReadAllText(path); }
            catch (Exception) { return false; }
            if (name == "settings.ini") return SameText(text, Seed.BuiltInIni());
            if (name == "bindings.ini") return SameText(text, KeyBindings.Default(false)) || SameText(text, KeyBindings.Default(true));
            return false;
        }

        // What is at `path` renamed out of the way (an empty folder is removed, a package's own file deleted); the
        // backup's path, null: none made.
        public static string Backup(string path, DateTime now)
        {
            if (File.Exists(path) && Packaged(path)) { File.Delete(path); return null; }
            if (File.Exists(path)) { string b = BackupName(path, now); File.Move(path, b); return b; }
            if (!Directory.Exists(path)) return null;
            if (Directory.GetFileSystemEntries(path).Length == 0) { Directory.Delete(path); return null; }
            string d = BackupName(path, now);
            Directory.Move(path, d);
            return d;
        }

        // `from` (a file or a folder) to `to`: moved, or copied into `to`.carrying and renamed when whole, so a copy
        // cancelled (OperationCanceledException) or failed leaves `to` as it was. What was at `to` is backed up.
        public static string Carry(string from, string to, bool move, DateTime now, Action<long> copied, Func<bool> cancelled)
        {
            bool file = File.Exists(from);
            if (move)
            {
                string kept = Backup(to, now);
                if (file) File.Move(from, to); else Directory.Move(from, to);
                return kept;
            }
            string temp = to + ".carrying";
            if (Directory.Exists(temp)) Directory.Delete(temp, true);   // a copy of ours cut short before
            if (File.Exists(temp)) File.Delete(temp);
            try
            {
                if (file) CopyFile(from, temp, copied, cancelled);
                else CopyTree(from, temp, copied, cancelled);
            }
            catch (Exception)
            {
                try { if (file) File.Delete(temp); else Directory.Delete(temp, true); } catch (Exception) { }
                throw;
            }
            string backup = Backup(to, now);
            if (file) File.Move(temp, to); else Directory.Move(temp, to);
            return backup;
        }

        public static void CopyTree(string from, string to, Action<long> copied, Func<bool> cancelled)
        {
            Directory.CreateDirectory(to);
            foreach (string f in Directory.GetFiles(from)) CopyFile(f, Path.Combine(to, Path.GetFileName(f)), copied, cancelled);
            foreach (string d in Directory.GetDirectories(from)) CopyTree(d, Path.Combine(to, Path.GetFileName(d)), copied, cancelled);
        }

        static void CopyFile(string from, string to, Action<long> copied, Func<bool> cancelled)
        {
            byte[] buffer = new byte[1 << 20];
            using (FileStream i = new FileStream(from, FileMode.Open, FileAccess.Read, FileShare.Read))
            using (FileStream o = new FileStream(to, FileMode.CreateNew, FileAccess.Write))
            {
                int n;
                while ((n = i.Read(buffer, 0, buffer.Length)) > 0)
                {
                    if (cancelled()) throw new OperationCanceledException();
                    o.Write(buffer, 0, n);
                    copied(n);
                }
            }
            File.SetLastWriteTimeUtc(to, File.GetLastWriteTimeUtc(from));
        }

        // The launcher's data or cache folder set inside the old folder (Folders page): back to the default (the user
        // folder's), which is where things are brought.
        public static void Unpoint(Store s, string source)
        {
            string root = Full(source) + "\\";
            foreach (string key in new string[] { "data_dir", "cache_dir" })
            {
                string v = s.Get(key, "");
                if (v.Length > 0 && (Full(v) + "\\").StartsWith(root, StringComparison.OrdinalIgnoreCase)) s.Set(key, "");
            }
            s.Save();
        }

        // Whether to ask at this start: not turned off, no saves in the data folder yet, and an older folder beside this
        // one has some.
        public static bool ShouldAsk(Store s, string here, out string source)
        {
            source = null;
            if (s.Get(AskKey, "") == "never") return false;
            if (HasSaves(Settings.Folder(s, "data_dir", Settings.Default(here, "data")))) return false;
            source = Newest(here, true);
            return source != null;
        }

        public static void NeverAsk(Store s) { s.Set(AskKey, "never"); s.Save(); }

        // ---- the windows ----

        // The first start's buttons; Esc and closing are Not now (it was the last button, Don't ask again: 1.4 review).
        public static readonly string[] FirstStartButtons = { "Bring over\u2026", "Not now", "Don't ask again" };
        public const int FirstStartCancel = 1;

        // The first start of a new version: asked once a start until the data folder has saves, or "Don't ask again".
        public static void FirstStart(IWin32Window owner, Store store, Action<string> done)
        {
            string source;
            if (!ShouldAsk(store, Here(), out source)) return;
            int answer = Larp.Ask.Choose(owner, "Bring over from an older version",
                "Found dilih-stable " + Version(source) + " in " + source + ", with saves.\n\nCopy its saves and settings into this version's data folder (" + Settings.DataDir(store)
                + "), with its keys and cache? Nothing in that folder is changed.\n\nNot now (or closing this window): asked again at the next start.",
                FirstStartCancel, FirstStartButtons);
            if (answer == 0) Ask(owner, store, source, done);
            else if (answer == 2) NeverAsk(store);
        }

        // The Folders page's button: a folder picker at this folder's parent, on the newest older folder.
        public static void Pick(IWin32Window owner, Store store, Action<string> done)
        {
            string here = Here();
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = "The older dilih-stable or larp-dilih folder to bring your keys, cache and (if you have none yet) saves from.";
                d.ShowNewFolderButton = false;
                d.SelectedPath = Newest(here, false) ?? Path.GetDirectoryName(Full(here)) ?? here;
                if (d.ShowDialog(owner) != DialogResult.OK) return;
                Ask(owner, store, d.SelectedPath, done);
            }
        }

        // What was found and what to bring, with checkboxes; then the carry-over with a progress bar.
        public static void Ask(IWin32Window owner, Store store, string source, Action<string> done)
        {
            source = Resolve(source);
            string here = Here(), why = Refuse(source, here);
            if (why != null) { Larp.Ask.Tell(owner, "Bring over", why); return; }
            if (CpuLevel.Running()) { Larp.Ask.Tell(owner, "Bring over", "larp is running: close it first."); return; }
            Unpoint(store, source);
            string larp = Settings.LarpExe();
            string oldData = Path.Combine(source, "data"), oldCache = Path.Combine(source, "cache"), oldControls = Path.Combine(source, Keys);
            string dataTo = Settings.DataDir(store), cacheTo = larp != null ? Settings.CacheDir(store, larp) : Settings.CacheDefault(Here());
            List<string> blobs = Missing(oldCache, cacheTo);
            long cacheSize = 0;
            foreach (string b in blobs) cacheSize += Size(Path.Combine(oldCache, b));
            bool move = SameDrive(source, cacheTo);
            bool roomy = move || Relocate.Free(cacheTo) - cacheSize >= Relocate.LowBytes;
            bool saves = HasSaves(oldData), mine = HasSaves(dataTo);
            using (Form f = Dialog("Bring over from an older version", 520, 328))
            {
                Label from = Theme.Label("From " + source + "\ndilih-stable " + Version(source), Theme.Small, Theme.Dim);
                from.AutoSize = false; from.SetBounds(16, 12, 488, 36);
                CheckBox data = Check(!saves ? "Saves: none there" : mine ? "Saves: yours here are kept (that folder's are not copied over them)"
                    : "Saves and settings (data\\, " + Bytes(Size(oldData)) + "): copied into " + dataTo, saves && !mine, 56);
                CheckBox cache = Check(blobs.Count > 0 ? "Cache (" + Bytes(cacheSize) + "): shaders, compiled pipelines and lists your cache lacks. " + (move ? "Moved: same drive." : roomy ? "Copied: another drive." : "Copied to a drive short of space.")
                    : "Cache: nothing there your cache lacks", blobs.Count > 0, 84);
                if (blobs.Count > 0 && !roomy) cache.Checked = false;
                bool own = BindingsDiffer(oldControls, Path.Combine(here, Keys));
                CheckBox controls = Check(own ? "Keys (bin\\bindings.ini): keep your own keys" : File.Exists(oldControls) ? "Keys: the old bindings.ini is this one's, or an older version's layout" : "Keys: no bin\\bindings.ini there", own, 112);
                List<string> vise = ViseFiles(Path.Combine(source, @"bin\vise"), Path.Combine(here, @"bin\vise"));
                CheckBox mods = Check(vise.Count > 0 ? "VISE: your own scripts, mods and plugins (" + vise.Count + " file" + (vise.Count == 1 ? "" : "s") + ")" : "VISE: nothing of your own there", vise.Count > 0, 140);
                Label note = Theme.Label("Into this version's data folder (" + dataTo + ") and cache folder (" + cacheTo + "). Nothing in the old folder is deleted; your saves are never overwritten. The settings.ini and keys replaced are kept as .before-carry-over-<date> copies.", Theme.Small, Theme.Dim);
                note.AutoSize = false; note.SetBounds(16, 176, 488, 72);
                Button go = Theme.Button("Bring over", true), cancel = Theme.Button("Cancel", false);
                go.SetBounds(316, 276, 104, 34);
                cancel.SetBounds(428, 277, 76, 32);
                go.Click += delegate { f.DialogResult = DialogResult.OK; f.Close(); };
                cancel.Click += delegate { f.Close(); };
                f.AcceptButton = go; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { from, data, cache, controls, mods, note, go, cancel });
                if (f.ShowDialog(owner) != DialogResult.OK || !(data.Checked || cache.Checked || controls.Checked || mods.Checked)) return;
                Run(owner, source, here, dataTo, cacheTo, data.Checked, cache.Checked ? blobs : new List<string>(), controls.Checked, mods.Checked ? vise : new List<string>(), move, cacheSize, done);
            }
        }

        // Checked when there is something to bring; else faint and fixed (a disabled box's text is unreadable here).
        static CheckBox Check(string text, bool on, int y)
        {
            CheckBox c = new CheckBox();
            c.Text = text; c.Font = Theme.Body; c.ForeColor = on ? Theme.Text : Theme.Faint; c.BackColor = Theme.Back; c.UseMnemonic = false;
            c.FlatStyle = FlatStyle.Flat; c.FlatAppearance.BorderColor = Theme.Edge;
            c.Checked = on; c.AutoCheck = on;
            c.SetBounds(16, y, 488, 24);
            return c;
        }

        static Form Dialog(string title, int w, int h)
        {
            Form f = new ScaledForm();
            f.Text = title;
            f.FormBorderStyle = FormBorderStyle.FixedDialog;
            f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
            f.StartPosition = FormStartPosition.CenterParent;
            f.BackColor = Theme.Back;
            f.AutoScaleMode = AutoScaleMode.None;
            f.ClientSize = new Size(w, h);
            return f;
        }

        // `work` off the window's thread, with a progress bar over `total` bytes and Cancel; `work` gets a step's text, the
        // bytes done and whether Cancel was pressed. Null when it finished, "cancelled", or the failure's message.
        public static string Progress(IWin32Window owner, string title, long total, Action<Action<string>, Action<long>, Func<bool>> work)
        {
            long copied = 0;
            total = Math.Max(1, total);
            bool stop = false;
            string error = null;
            using (Form f = Dialog(title, 440, 112))
            {
                Label said = Theme.Label("Starting...", Theme.Small, Theme.Dim);
                said.AutoSize = false; said.SetBounds(16, 12, 408, 20);
                ProgressBar bar = new ProgressBar();
                bar.SetBounds(16, 38, 408, 16); bar.Maximum = 1000;
                Button cancel = Theme.Button("Cancel", false);
                cancel.SetBounds(348, 68, 76, 32);
                cancel.Click += delegate { stop = true; cancel.Enabled = false; said.Text = "Cancelling..."; };
                f.Controls.AddRange(new Control[] { said, bar, cancel });
                f.ControlBox = false;
                // Esc is Cancel (not the form's CancelButton: that would close the window while the copying goes on).
                f.KeyPreview = true;
                f.KeyDown += delegate(object o, KeyEventArgs e) { if (e.KeyCode == System.Windows.Forms.Keys.Escape && cancel.Enabled) { e.Handled = true; cancel.PerformClick(); } };
                Action<string> step = text => f.BeginInvoke((MethodInvoker)delegate { if (!stop) said.Text = text; });
                f.Shown += delegate
                {
                    ThreadPool.QueueUserWorkItem(delegate
                    {
                        Action<long> add = n =>
                        {
                            long was = copied; copied += n;
                            if (copied * 1000 / total != was * 1000 / total)
                                f.BeginInvoke((MethodInvoker)delegate { bar.Value = (int)Math.Min(1000, copied * 1000 / total); });
                        };
                        try { work(step, add, () => stop); }
                        catch (OperationCanceledException) { error = "cancelled"; }
                        catch (Exception e) { error = e.Message; }
                        f.BeginInvoke((MethodInvoker)delegate { f.Close(); });
                    });
                };
                f.ShowDialog(owner);
            }
            return error;
        }

        // The carry-over with a progress bar; `done` gets what came over.
        static void Run(IWin32Window owner, string source, string here, string dataTo, string cacheTo, bool data, List<string> blobs, bool controls, List<string> vise, bool move, long cacheSize, Action<string> done)
        {
            List<string> came = new List<string>(), kept = new List<string>();
            DateTime now = DateTime.Now;
            long total = 1 + (data ? Size(Path.Combine(source, "data")) : 0) + (controls ? Size(Path.Combine(source, Keys)) : 0) + (!move ? cacheSize : 0);
            string error = Progress(owner, "Bringing over", total, delegate(Action<string> step, Action<long> add, Func<bool> cancelled)
            {
                if (controls)
                {
                    step("Copying bin\\bindings.ini...");
                    string b = Carry(Path.Combine(source, Keys), Path.Combine(here, Keys), false, now, add, cancelled);
                    if (b != null) kept.Add(Path.GetFileName(b));
                    came.Add("your keys");
                }
                if (vise.Count > 0)
                {
                    step("Copying your VISE scripts, mods and plugins...");
                    foreach (string rel in vise)
                    {
                        if (cancelled()) throw new OperationCanceledException();
                        string to = Path.Combine(here, @"bin\vise\" + rel);
                        if (File.Exists(to)) kept.Add(Path.GetFileName(Backup(to, now)));   // vise.ini only (ViseFiles)
                        Seed.CopyChecked(Path.Combine(source, @"bin\vise\" + rel), to);
                    }
                    came.Add("your VISE files (" + vise.Count + ")");
                }
                if (data)
                {
                    if (cancelled()) throw new OperationCanceledException();
                    step("Copying saves and settings into " + dataTo + "...");
                    // Asked for, with no saves here yet: the old folder's settings.ini wins over the one this data folder
                    // was started with (the package's default), which is kept as a .before-carry-over copy.
                    foreach (string title in Directory.GetDirectories(Path.Combine(source, "data")))
                    {
                        string mine = Path.Combine(Path.Combine(dataTo, Path.GetFileName(title)), "settings.ini");
                        if (File.Exists(Path.Combine(title, "settings.ini")) && File.Exists(mine)) { string b = Backup(mine, now); if (b != null) kept.Add(Path.GetFileName(b)); }
                    }
                    Seed.Result r = Seed.Data(Path.Combine(source, "data"), dataTo, null);
                    foreach (string line in r.Lines) Store.Note(line);
                    if (r.Error != null) throw new IOException(r.Error);
                    if (r.Saves > 0) came.Add(r.Saves + " save files (into " + dataTo + ")");
                    else if (r.Settings) came.Add("settings.ini");
                }
                foreach (string b in blobs)
                {
                    if (cancelled()) throw new OperationCanceledException();
                    step(move ? "Moving the cache..." : "Copying the cache (" + Bytes(cacheSize) + ")...");
                    string to = Path.Combine(cacheTo, b);
                    Directory.CreateDirectory(Path.GetDirectoryName(to));
                    Carry(Path.Combine(Path.Combine(source, "cache"), b), to, move, now, add, cancelled);
                }
                if (blobs.Count > 0) came.Add("the cache (" + Bytes(cacheSize) + (move ? ", moved)" : ", copied)"));
            });
            string report = came.Count == 0 ? "Nothing brought over" : "Brought over from " + Path.GetFileName(Full(source)) + ": " + string.Join(", ", came.ToArray());
            if (error == "cancelled") report += ". Cancelled: what was not finished stays in the old folder";
            else if (error != null) report += ". Stopped: " + error;
            if (kept.Count > 0) report += ". What was here is kept as " + string.Join(", ", kept.ToArray());
            Store.Note(report);
            done(report + ".");
        }
    }
}
