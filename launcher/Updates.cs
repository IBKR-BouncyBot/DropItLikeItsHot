// "Update & Restart" (1.4): once a start (Check for updates at start, on by default since the 1.4 test; this is network
// access) or when Check for updates is pressed, the launcher asks GitHub's API for the public repository's latest release
// (anonymous, a generic User-Agent, nothing of this PC in the request). When it is newer, the Play tab offers it;
// only the player's click installs it. Install downloads the release's zip and its SHA256SUMS asset, refuses the zip
// when SHA256SUMS is missing or does not list it with the same SHA-256, unpacks it beside this version, puts its files
// in place of this version's, keeps the player's own files (settings, saves, the cache, keys, add-ons) and restarts the
// launcher. The replaced program files are moved into update\before-<version>\ only while they are put in place (to put
// them back on a failure); afterwards they are deleted (owner 12-12: no old files kept), and what was locked (the
// running launcher) goes at the next start (Relocate.Tidy).
//
// SHA256SUMS (an asset of the release named SHA256SUMS or SHA256SUMS.txt): `sha256sum` output, one line a file,
//   <64 hex digits><two spaces, or a space and '*'><file name>
// e.g. "3f5c...e9  dilih-stable-1.4.zip". Upper or lower case hex; other lines are ignored.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;

namespace Larp
{
    static class Updates
    {
        public const string Repo = "RicerBoy/DropItLikeItsHot";
        const string Api = "https://api.github.com/repos/" + Repo + "/releases/latest";
        const string Pages = "https://github.com/" + Repo + "/releases/";

        // This launcher's version, three parts ("1.4.0").
        public static readonly string Current = Assembly.GetExecutingAssembly().GetName().Version.ToString(3);

        // The release's label as players read it ("1.5 RC2": Launcher.cs's AssemblyInformationalVersion), for display
        // only: versions are compared by Current.
        public static readonly string Label = LabelOf(Assembly.GetExecutingAssembly());

        static string LabelOf(Assembly a)
        {
            object[] info = a.GetCustomAttributes(typeof(AssemblyInformationalVersionAttribute), false);
            string label = info.Length > 0 ? ((AssemblyInformationalVersionAttribute)info[0]).InformationalVersion : null;
            return string.IsNullOrWhiteSpace(label) ? Current : label.Trim();
        }

        public class Release { public string Version, Tag, Page, Zip, ZipUrl, Sums, SumsUrl; public long ZipSize; }

        public const string CheckKey = "update_check";

        // Whether to ask GitHub at this start (network access: one anonymous request to GitHub's API, nothing of this PC
        // sent): only once the player said Yes to the first start's question (owner 12-12: asked once, AGENTS.md: no
        // network access without consent), update_check=on in launcher.ini (the Check for updates at start row), and
        // LARP_LAUNCHER_NO_UPDATE_CHECK=1 not set. The Check for updates link asks whatever this says.
        public static bool Wanted(Store s)
        {
            return s.Get(CheckKey, "") == "on" && !Held();
        }

        static bool Held() { return Environment.GetEnvironmentVariable("LARP_LAUNCHER_NO_UPDATE_CHECK") == "1"; }

        // Whether the first start's question is due: never answered (no update_check in launcher.ini; an existing
        // value, on or off, is the answer) and not held off by LARP_LAUNCHER_NO_UPDATE_CHECK=1.
        public static bool Unanswered(Store s) { return s.Get(CheckKey, "").Length == 0 && !Held(); }

        // The question's text and its answer stored (Esc or closing: No).
        public const string AskText = "Check for updates when the launcher starts?\n\nYes: at each start the launcher asks GitHub for "
            + "this project's latest release (one anonymous request to api.github.com; nothing about this PC is sent). A newer "
            + "version shows a banner on the Play tab; nothing is downloaded or installed unless you press Update & Restart.\n\n"
            + "No: it never goes online by itself; the Play tab's Check for updates link asks when you press it.\n\n"
            + "Change it any time: Settings > Game & Folders > Check for updates at start.";

        public static void Answer(Store s, int answer)
        {
            s.Set(CheckKey, answer == 0 ? "on" : "off");
            s.Save();
            Store.Note("update check at start: " + (answer == 0 ? "on" : "off") + " (" + (answer == 0 ? "Yes" : answer == 1 ? "No" : "the question was closed, as No") + ")");
        }

        // Why there is no check at this start, for launcher.log.
        public static string Why(Store s)
        {
            return Held() ? "LARP_LAUNCHER_NO_UPDATE_CHECK=1" : s.Get(CheckKey, "").Length == 0 ? "not answered yet" : "Check for updates at start: Off";
        }

        static WebClient Web()
        {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
            WebClient web = new WebClient();
            // A generic name: no user, PC or version in the request.
            web.Headers[HttpRequestHeader.UserAgent] = "larp-launcher";
            return web;
        }

        // The latest release, as GitHub's API says (null: none, or not one of this repository's).
        public static Release Latest()
        {
            using (WebClient web = Web())
            {
                web.Headers[HttpRequestHeader.Accept] = "application/vnd.github+json";
                return Parse(web.DownloadString(Api));
            }
        }

        // The API's answer read: its tag, its page and its assets' download links (only this repository's own). The
        // zip: the one whose name starts with dilih-stable (1.4 on), else larp-dilih (the name of the releases before), else
        // the first; SHA256SUMS or SHA256SUMS.txt.
        public static Release Parse(string json)
        {
            Match tag = Regex.Match(json ?? "", "\"tag_name\"\\s*:\\s*\"([^\"]+)\"");
            if (!tag.Success) return null;
            Release r = new Release { Tag = tag.Groups[1].Value };
            r.Version = r.Tag.TrimStart('v', 'V');
            r.Page = Pages + "tag/" + Uri.EscapeDataString(r.Tag);
            int from = 0;
            foreach (Match m in Regex.Matches(json, "\"browser_download_url\"\\s*:\\s*\"([^\"]+)\""))
            {
                string url = m.Groups[1].Value;
                // The asset's size: GitHub gives it before the link, in the same asset (none: 0).
                long size = 0;
                foreach (Match s in Regex.Matches(json.Substring(from, m.Index - from), "\"size\"\\s*:\\s*(\\d+)")) long.TryParse(s.Groups[1].Value, out size);
                from = m.Index + m.Length;
                // Only this repository's own download links for this very tag (1.4 review: read as a URL, not a prefix).
                string name = Fetch.ReleaseAsset(url, Repo, r.Tag);
                if (name == null || !MfgUnlocker.Plain(name) || Fetch.Changed(name)) continue;
                if (name.Equals("SHA256SUMS", StringComparison.OrdinalIgnoreCase) || name.Equals("SHA256SUMS.txt", StringComparison.OrdinalIgnoreCase)) { r.Sums = name; r.SumsUrl = url; }
                else if (name.EndsWith(".zip", StringComparison.OrdinalIgnoreCase) && (r.Zip == null || Rank(name) > Rank(r.Zip)))
                { r.Zip = name; r.ZipUrl = url; r.ZipSize = size; }
            }
            return r;
        }

        // How much a zip's name says it is our package: 2 dilih-stable (1.4 on), 1 larp-dilih (the releases before), 0 other.
        public static int Rank(string zip)
        {
            if (zip.StartsWith("dilih-stable", StringComparison.OrdinalIgnoreCase)) return 2;
            return zip.StartsWith("larp-dilih", StringComparison.OrdinalIgnoreCase) ? 1 : 0;
        }

        // The launchers a package may have, the newest name first: dilih-stable.exe (1.4 on), larp-launcher.exe (before).
        public static readonly string[] LauncherNames = { "dilih-stable.exe", "larp-launcher.exe" };

        // A version's numbers ("v1.4.2-rc1" -> 1, 4, 2): its leading dotted digits.
        public static List<int> Parts(string v)
        {
            List<int> parts = new List<int>();
            Match m = Regex.Match((v ?? "").Trim().TrimStart('v', 'V'), @"^\d+(\.\d+)*");
            // At most 8 parts of at most 9 digits: a tag from the network never overflows (1.4 review).
            if (m.Success && m.Value.Length <= 64)
                foreach (string p in m.Value.Split('.'))
                {
                    int n;
                    if (parts.Count == 8 || p.Length > 9 || !int.TryParse(p, NumberStyles.None, CultureInfo.InvariantCulture, out n)) break;
                    parts.Add(n);
                }
            return parts;
        }

        // Whether version `a` is newer than `b` (missing parts are 0: 1.4 = 1.4.0).
        public static bool Newer(string a, string b)
        {
            List<int> x = Parts(a), y = Parts(b);
            if (x.Count == 0) return false;
            for (int i = 0; i < Math.Max(x.Count, y.Count); i++)
            {
                int p = i < x.Count ? x[i] : 0, q = i < y.Count ? y[i] : 0;
                if (p != q) return p > q;
            }
            return false;
        }

        // The SHA-256 SHA256SUMS gives for `name` (upper case), or null when it does not list it.
        public static string Sum(string sums, string name)
        {
            foreach (string raw in (sums ?? "").Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length < 66 || !MfgUnlocker.Hex(line.Substring(0, 64)) || line[64] != ' ') continue;
                string file = line.Substring(65).TrimStart(' ', '*').Trim();
                if (file.Equals(name, StringComparison.Ordinal)) return line.Substring(0, 64).ToUpperInvariant();
            }
            return null;
        }

        // Whether the package's file at `rel` (backslashes, from the package's folder) is the player's and stays as it
        // is when `exists` here (and VISE's scripts, PlayersVise). The saves, settings.ini and cache are the install's
        // own (data\ and cache\, Settings.Default; 1.4.0 kept them in the user folder), kept as they are (an older package's
        // data\<title>\settings.ini is not put over the player's), and the keys (bin\bindings.ini), the MFG Unlocker
        // (bin\mfg\), VISE's vise.ini and mods\ and the updater's own update\. A file the player does not have is put in.
        public static bool Keep(string rel, bool exists)
        {
            if (!exists) return false;
            string r = rel.Replace('/', '\\').TrimStart('\\').ToLowerInvariant(), name = Path.GetFileName(r);
            foreach (string dir in new string[] { "data\\", "cache\\", "bin\\mfg\\", "bin\\vise\\mods\\", "update\\" })
                if (r.StartsWith(dir, StringComparison.Ordinal)) return true;
            return r == "bin\\bindings.ini" || r == "bin\\vise\\vise.ini" || name == "launcher.ini";
        }

        // VISE in bin\vise\ (1.4.0's package had it; since then the launcher downloads it when asked): its program files (vise_core.dll, plugins, profiles, licences) are
        // replaced by an update; the player's are kept: vise.ini and mods\ (Keep), and scripts\ once the install has one
        // (a script the player deleted or renamed, as the autosave to turn it off, is not put back).
        public static bool PlayersVise(string rel, string root)
        {
            string r = rel.Replace('/', '\\').TrimStart('\\').ToLowerInvariant();
            return r.StartsWith("bin\\vise\\scripts\\", StringComparison.Ordinal) && Directory.Exists(Path.Combine(root, @"bin\vise\scripts"));
        }

        // A zip entry's path inside the package's top folder (backslashes), or null for one left out: a folder, the top
        // folder itself, or a path that would leave the package's folder.
        public static string Entry(string fullName)
        {
            string[] parts = fullName.Replace('\\', '/').Split('/');
            if (parts.Length < 2 || parts[parts.Length - 1].Length == 0) return null;
            List<string> rest = new List<string>();
            for (int i = 1; i < parts.Length; i++)
            {
                string p = parts[i];
                if (p.Length == 0 || p == "." || p == ".." || p.IndexOf(':') >= 0 || p.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0 || Fetch.Changed(p)) return null;
                rest.Add(p);
            }
            return string.Join("\\", rest.ToArray());
        }

        static string Sha(Stream f)
        {
            using (SHA256 h = SHA256.Create()) return BitConverter.ToString(h.ComputeHash(f)).Replace("-", "");
        }

        // A before-<version>\ whose update was put in place to the end (Install writes it after Apply): only such a
        // folder is cleared later (1.4 review: a folder of a rollback that failed holds the only copy of some files).
        public const string Applied = "applied.txt";

        // Downloads, checks and installs release `r` into the package's folder `root`; `step` says each step. Returns the
        // launcher to start (the new one). Throws with the reason on any failure: until the zip checked out and was
        // unpacked nothing here changed; a failure while files are put in place puts the replaced ones back.
        public static string Install(Release r, string root, string launcherExe, Action<string> step)
        {
            if (r.ZipUrl == null) throw new InvalidDataException("the release has no zip.");
            if (r.SumsUrl == null) throw new InvalidDataException("the release has no SHA256SUMS to check the download against, so it is refused.");
            string work = Path.Combine(root, "update"), zip = Path.Combine(work, r.Zip + ".download"), staged = Path.Combine(work, "new-" + r.Version);
            string before = Path.Combine(work, "before-" + Current);
            Directory.CreateDirectory(work);
            if (r.ZipSize > Fetch.UpdateZipCap) throw new InvalidDataException(r.Zip + " is bigger than " + (Fetch.UpdateZipCap >> 20) + " MB, so it is refused.");
            string sha;
            using (WebClient web = Web())
            {
                step("Checking dilih-stable " + r.Version + "'s SHA256SUMS…");
                sha = Sum(Encoding.UTF8.GetString(Fetch.Bytes(web, r.SumsUrl, 1 << 20, "SHA256SUMS")), r.Zip);
                if (sha == null) throw new InvalidDataException("the release's SHA256SUMS does not list " + r.Zip + ", so it is refused.");
                step("Downloading " + r.Zip + "…");
                Fetch.Download(web, r.ZipUrl, zip, Fetch.UpdateZipCap, r.Zip);
            }
            try
            {
                if (Directory.Exists(staged)) Directory.Delete(staged, true);   // ours, from a try cut short
                List<string> files = new List<string>();
                // Checked and unpacked from one open of the file, shared with no one (1.4 review: nothing can change it
                // between the check and the unpacking).
                using (FileStream z = new FileStream(zip, FileMode.Open, FileAccess.Read, FileShare.None))
                {
                    if (Sha(z) != sha) throw new InvalidDataException(r.Zip + " does not match its SHA-256 in SHA256SUMS, so it is refused.");
                    step("Unpacking…");
                    z.Position = 0;
                    long unpacked = 0;
                    using (ZipArchive a = new ZipArchive(z, ZipArchiveMode.Read, true))
                        foreach (ZipArchiveEntry e in a.Entries)
                        {
                            string rel = Entry(e.FullName);
                            if (rel == null) continue;
                            string to = Path.Combine(staged, rel);
                            if (!Fetch.Inside(staged, to)) throw new InvalidDataException(r.Zip + ": " + e.FullName + " would be written outside the update's folder, so it is refused.");
                            Directory.CreateDirectory(Path.GetDirectoryName(to));
                            using (Stream i = e.Open())
                            using (FileStream o = new FileStream(to, FileMode.CreateNew, FileAccess.Write))
                                unpacked += Fetch.Copy(i, o, Fetch.UpdateUnpackCap - unpacked, r.Zip + " unpacked");
                            files.Add(rel);
                        }
                }
                if (!files.Exists(f => f.Equals("bin\\larp.exe", StringComparison.OrdinalIgnoreCase)))
                    throw new InvalidDataException(r.Zip + " has no bin\\larp.exe: not a dilih-stable package.");
                step("Putting dilih-stable " + r.Version + " in place…");
                Apply(staged, root, before, files);
                try { File.WriteAllText(Path.Combine(before, Applied), r.Version + "\r\n"); }
                catch (Exception ex) { Store.Warn("update: " + before + " could not be marked as applied; it is kept", ex); }
                Store.Note("update: dilih-stable " + r.Version + " put in place of " + Current + "; the replaced program files deleted" + (Clear(before) ? "" : " (the running launcher at the next start)"));
            }
            finally
            {
                try { File.Delete(zip); } catch (Exception ex) { Store.Warn("update: the download could not be deleted", ex); }
                try { if (Directory.Exists(staged)) Directory.Delete(staged, true); } catch (Exception ex) { Store.Warn("update: the unpacked copy could not be deleted", ex); }
            }
            foreach (string name in LauncherNames)
                if (File.Exists(Path.Combine(root, name))) return Path.Combine(root, name);
            return launcherExe;
        }

        // `before` (the replaced program files) deleted when its update was put in place to the end (Applied); false when
        // it was not, or a file there is still in use (the running launcher). A link or junction in it is removed as a
        // link, never followed (1.4 review).
        public static bool Clear(string before)
        {
            if (!Directory.Exists(before)) return true;
            if (!File.Exists(Path.Combine(before, Applied))) return false;
            bool all = Empty(before);
            if (all) try { Directory.Delete(before, false); } catch (IOException) { all = false; } catch (UnauthorizedAccessException) { all = false; }
            return all;
        }

        // Everything in `dir` deleted, folders deepest first, links as links (the marker last); false: something stays.
        static bool Empty(string dir)
        {
            bool all = true;
            try
            {
                foreach (string d in Directory.GetDirectories(dir))
                {
                    if ((File.GetAttributes(d) & FileAttributes.ReparsePoint) != 0) { Directory.Delete(d, false); continue; }
                    if (Empty(d)) Directory.Delete(d, false); else all = false;
                }
                foreach (string f in Directory.GetFiles(dir))
                    if (!Path.GetFileName(f).Equals(Applied, StringComparison.OrdinalIgnoreCase)) File.Delete(f);
                if (all) foreach (string f in Directory.GetFiles(dir)) File.Delete(f);
            }
            catch (IOException) { all = false; }
            catch (UnauthorizedAccessException) { all = false; }
            return all;
        }

        // Each of `files` (from `staged`) in place in `root`, the one it replaces moved into `before`; the player's own
        // files kept (Keep). A failure moves everything back as it was and throws.
        public static void Apply(string staged, string root, string before, List<string> files)
        {
            List<KeyValuePair<string, string>> done = new List<KeyValuePair<string, string>>();   // (rel, its backup or null)
            try
            {
                foreach (string rel in files)
                {
                    string dest = Path.Combine(root, rel), from = Path.Combine(staged, rel);
                    if (Keep(rel, File.Exists(dest)) || PlayersVise(rel, root)) continue;
                    string kept = null;
                    if (File.Exists(dest))
                    {
                        kept = Path.Combine(before, rel);
                        Directory.CreateDirectory(Path.GetDirectoryName(kept));
                        if (File.Exists(kept)) File.Delete(kept);   // an earlier update's copy of the same version
                        // The running launcher can be renamed (not overwritten): moved aside like every other file.
                        File.Move(dest, kept);
                    }
                    done.Add(new KeyValuePair<string, string>(rel, kept));
                    Directory.CreateDirectory(Path.GetDirectoryName(dest));
                    File.Move(from, dest);
                }
            }
            catch (Exception)
            {
                for (int i = done.Count - 1; i >= 0; i--)
                {
                    string dest = Path.Combine(root, done[i].Key);
                    try
                    {
                        if (File.Exists(dest)) File.Move(dest, Path.Combine(staged, done[i].Key));
                        if (done[i].Value != null) File.Move(done[i].Value, dest);
                    }
                    // The older file stays in before-<version>\ (not cleared: no Applied there).
                    catch (Exception ex) { Store.Warn("update: " + done[i].Key + " could not be put back" + (done[i].Value != null ? " (the old one is in " + done[i].Value + ")" : ""), ex); }
                }
                throw;
            }
        }
    }
}
