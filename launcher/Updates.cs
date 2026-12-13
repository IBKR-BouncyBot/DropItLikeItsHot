// "Update to X.Y" (1.4): when Check for updates is pressed, or once a start with Check for updates at start on (off by
// default), the launcher asks GitHub's API for the public repository's latest release
// (anonymous, a generic User-Agent, nothing of this PC in the request). When it is newer, the Play tab offers it;
// only the player's click installs it. Install downloads the release's zip and its SHA256SUMS asset, refuses the zip
// when SHA256SUMS is missing or does not list it with the same SHA-256, unpacks it beside this version, puts its files
// in place of this version's (each replaced file kept in update\before-<version>\), keeps the player's own files
// (settings, saves, the cache, keys, add-ons) and restarts the launcher.
//
// SHA256SUMS (an asset of the release named SHA256SUMS or SHA256SUMS.txt): `sha256sum` output, one line a file,
//   <64 hex digits><two spaces, or a space and '*'><file name>
// e.g. "3f5c...e9  dilih-stable-1.4.zip". Upper or lower case hex; other lines are ignored.
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.RegularExpressions;

namespace Larp
{
    static class Updates
    {
        public const string Repo = "RicerBoy/DropItLikeItsHot";
        const string Api = "https://api.github.com/repos/" + Repo + "/releases/latest";
        const string Downloads = "https://github.com/" + Repo + "/releases/download/";
        const string Pages = "https://github.com/" + Repo + "/releases/";

        // This launcher's version, three parts ("1.4.0").
        public static readonly string Current = Assembly.GetExecutingAssembly().GetName().Version.ToString(3);

        public class Release { public string Version, Tag, Page, Zip, ZipUrl, Sums, SumsUrl; }

        // Whether to ask at this start: only when turned on (update_check=on in launcher.ini, the Check for updates at start
        // row; off by default since 1.4: no network without a button press, AGENTS.md), and not LARP_LAUNCHER_NO_UPDATE_CHECK=1.
        // Check for updates asks whatever this says.
        public static bool Wanted(Store s)
        {
            return s.Get("update_check", "off") == "on" && Environment.GetEnvironmentVariable("LARP_LAUNCHER_NO_UPDATE_CHECK") != "1";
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
            foreach (Match m in Regex.Matches(json, "\"browser_download_url\"\\s*:\\s*\"([^\"]+)\""))
            {
                string url = m.Groups[1].Value;
                if (!url.StartsWith(Downloads, StringComparison.Ordinal)) continue;
                string name = Uri.UnescapeDataString(url.Substring(url.LastIndexOf('/') + 1));
                if (!MfgUnlocker.Plain(name)) continue;
                if (name.Equals("SHA256SUMS", StringComparison.OrdinalIgnoreCase) || name.Equals("SHA256SUMS.txt", StringComparison.OrdinalIgnoreCase)) { r.Sums = name; r.SumsUrl = url; }
                else if (name.EndsWith(".zip", StringComparison.OrdinalIgnoreCase) && (r.Zip == null || Rank(name) > Rank(r.Zip)))
                { r.Zip = name; r.ZipUrl = url; }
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
            if (m.Success) foreach (string p in m.Value.Split('.')) parts.Add(int.Parse(p));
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
        // is when `exists` here (and VISE's scripts, PlayersVise). Since 1.4 the saves, settings.ini and cache live in the user folder (Settings.UserDir),
        // which an update never touches; in the install folder: the keys (bin\bindings.ini), the MFG Unlocker (bin\mfg\),
        // VISE's vise.ini and mods\, the updater's own update\, and a data\ or cache\ an install still has (an older layout's, or a
        // cache kept beside the install; the package's data\<title>\settings.ini, the seed of a new user folder, is not
        // replaced where the player has one). A file the player does not have is put in.
        public static bool Keep(string rel, bool exists)
        {
            if (!exists) return false;
            string r = rel.Replace('/', '\\').TrimStart('\\').ToLowerInvariant(), name = Path.GetFileName(r);
            foreach (string dir in new string[] { "data\\", "cache\\", "bin\\mfg\\", "bin\\vise\\mods\\", "update\\" })
                if (r.StartsWith(dir, StringComparison.Ordinal)) return true;
            return r == "bin\\bindings.ini" || r == "bin\\vise\\vise.ini" || name == "launcher.ini";
        }

        // VISE (bundled since 1.4) in bin\vise\: its program files (vise_core.dll, plugins, profiles, licences) are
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
                if (p.Length == 0 || p == "." || p == ".." || p.IndexOf(':') >= 0 || p.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0) return null;
                rest.Add(p);
            }
            return string.Join("\\", rest.ToArray());
        }

        static string Sha(string file)
        {
            using (SHA256 h = SHA256.Create())
            using (FileStream f = File.OpenRead(file))
                return BitConverter.ToString(h.ComputeHash(f)).Replace("-", "");
        }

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
            string sha;
            using (WebClient web = Web())
            {
                step("Checking dilih-stable " + r.Version + "'s SHA256SUMS…");
                sha = Sum(web.DownloadString(r.SumsUrl), r.Zip);
                if (sha == null) throw new InvalidDataException("the release's SHA256SUMS does not list " + r.Zip + ", so it is refused.");
                step("Downloading " + r.Zip + "…");
                web.DownloadFile(r.ZipUrl, zip);
            }
            try
            {
                if (Sha(zip) != sha) throw new InvalidDataException(r.Zip + " does not match its SHA-256 in SHA256SUMS, so it is refused.");
                step("Unpacking…");
                if (Directory.Exists(staged)) Directory.Delete(staged, true);   // ours, from a try cut short
                List<string> files = new List<string>();
                using (ZipArchive a = new ZipArchive(File.OpenRead(zip), ZipArchiveMode.Read))
                    foreach (ZipArchiveEntry e in a.Entries)
                    {
                        string rel = Entry(e.FullName);
                        if (rel == null) continue;
                        string to = Path.Combine(staged, rel);
                        Directory.CreateDirectory(Path.GetDirectoryName(to));
                        using (Stream i = e.Open())
                        using (FileStream o = new FileStream(to, FileMode.CreateNew, FileAccess.Write)) i.CopyTo(o);
                        files.Add(rel);
                    }
                if (!files.Exists(f => f.Equals("bin\\larp.exe", StringComparison.OrdinalIgnoreCase)))
                    throw new InvalidDataException(r.Zip + " has no bin\\larp.exe: not a dilih-stable package.");
                step("Putting dilih-stable " + r.Version + " in place…");
                Apply(staged, root, before, files);
            }
            finally
            {
                try { File.Delete(zip); } catch (Exception) { }
                try { if (Directory.Exists(staged)) Directory.Delete(staged, true); } catch (Exception) { }
            }
            foreach (string name in LauncherNames)
                if (File.Exists(Path.Combine(root, name))) return Path.Combine(root, name);
            return launcherExe;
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
                    catch (Exception) { }
                }
                throw;
            }
        }
    }
}
