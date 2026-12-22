// The VISE button (owner 2026-12-08: "look into adding this to our game natively"; 12-12: not in the package after all,
// downloaded only when the player presses Install). Downloads the newest Windows runner
// bundle of github.com/letilav0/VISE (MIT; someone else's script extender), checks it
// against the release's SHA256SUMS.txt and unpacks only VISE's own files (vise-bundle.json too, #435) into bin\vise\, where larp.exe starts it
// (apps/larp/src/mods.rs, load_vise). Left out: its xinput1_4.dll (larp starts the core itself), its installer, tools
// and SDK; nothing from the zip is run. The player's vise.ini, scripts and mods are kept, and each plugin stays where the
// player put it (plugins\ or plugins\.disabled\, VISE's own off folder; 1.4.0's plugins\disabled\ counts too); a new
// plugin goes into plugins\.disabled\ (off until the player turns it on, ViseParts), and a script the player turned off
// (scripts\.disabled\) is not put back on.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Security.Cryptography;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    static class Vise
    {
        // GitHub sends latest/download/<name> to the newest release's file of that name.
        const string Latest = "https://github.com/letilav0/VISE/releases/latest/download/";
        const string ZipStart = "VISE-Runner-Bundle-", ZipEnd = "-windows-x64.zip";
        const string Title = "VISE";
        // Written by Install, read by larp.exe for its "VISE loaded (version …)" line.
        const string VersionFile = "VISE-version.txt";

        // SHA256SUMS.txt: "<sha256>  <name>" a line; the Windows runner bundle's (VISE-Runner-Bundle-0.3.1-windows-x64.zip).
        // The name goes into a URL, so only letters, digits, '.', '-' and '_' are taken.
        public static bool ParseSums(string text, out string zip, out string zipSha)
        {
            zip = zipSha = null;
            foreach (string raw in (text ?? "").Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length < 66 || !MfgUnlocker.Hex(line.Substring(0, 64)) || line[64] != ' ') continue;
                string name = line.Substring(64).Trim().TrimStart('*');
                if (name.StartsWith(ZipStart, StringComparison.OrdinalIgnoreCase) && name.EndsWith(ZipEnd, StringComparison.OrdinalIgnoreCase)
                    && name.Length > ZipStart.Length + ZipEnd.Length && MfgUnlocker.Plain(name)) { zip = name; zipSha = line.Substring(0, 64).ToUpperInvariant(); }
            }
            return zip != null;
        }

        // VISE-Runner-Bundle-0.3.1-windows-x64.zip -> 0.3.1
        public static string Version(string zip) { return zip.Substring(ZipStart.Length, zip.Length - ZipStart.Length - ZipEnd.Length); }

        // Where the bundle's entry `entry` (under its folder `top`) goes in bin\vise\ (backslashes), or null for one left
        // out. keep: a copy the player already has stays as it is (vise.ini, scripts, the mods\ notes).
        public static string Target(string entry, string top, out bool keep)
        {
            keep = false;
            if (!entry.StartsWith(top + "/", StringComparison.Ordinal)) return null;
            string[] parts = entry.Substring(top.Length + 1).Split('/');
            foreach (string p in parts) if (p.Length == 0 || p == "." || p == ".." || !MfgUnlocker.Plain(p) || Fetch.Changed(p)) return null;
            string name = parts[parts.Length - 1], ext = Path.GetExtension(name).ToLowerInvariant();
            bool ok;
            if (parts.Length == 1)
            {
                keep = name.Equals("vise.ini", StringComparison.OrdinalIgnoreCase);
                // vise-bundle.json: the bundle's notes, where mod installers read VISE's version (#435); VISE's own,
                // replaced on every install like vise_core.dll.
                ok = keep || name.Equals("vise_core.dll", StringComparison.OrdinalIgnoreCase) || name.Equals("vise-bundle.json", StringComparison.OrdinalIgnoreCase);
            }
            else switch (parts[0].ToLowerInvariant())
            {
                case "profiles": ok = parts.Length == 2 && ext == ".json"; break;
                case "plugins": ok = parts.Length == 2 && ext == ".asi"; break;
                case "licenses": ok = parts.Length == 2 && ext == ".txt"; break;
                case "scripts": ok = keep = ext == ".luau" || ext == ".lua"; break;
                case "mods": ok = keep = ext == ".txt"; break;
                default: ok = false; break;
            }
            return ok ? string.Join("\\", parts) : null;
        }

        // A file where the player keeps it: a plugin in plugins\ or plugins\.disabled\ (1.4.0's plugins\disabled\ too), a
        // new plugin off in plugins\.disabled\; a script turned off stays in scripts\.disabled\.
        public static string Place(string rel, Predicate<string> exists)
        {
            if (exists(rel)) return rel;
            string[] parts = rel.Split('\\');
            if (parts.Length != 2) return rel;
            if (parts[0].Equals("scripts", StringComparison.OrdinalIgnoreCase))
            {
                string offScript = ViseParts.ScriptsOff + "\\" + parts[1];
                return exists(offScript) ? offScript : rel;
            }
            if (!parts[0].Equals("plugins", StringComparison.OrdinalIgnoreCase)) return rel;
            string old = ViseParts.PluginsOffOld + "\\" + parts[1];
            return exists(old) ? old : ViseParts.PluginsOff + "\\" + parts[1];
        }

        // The version in bin\vise\ ("" for a hand install without the version file), or null: none there.
        public static string Installed(string larpExe)
        {
            if (larpExe == null) return null;
            string dir = Path.Combine(Path.GetDirectoryName(larpExe), "vise");
            if (!File.Exists(Path.Combine(dir, "vise_core.dll"))) return null;
            string file = Path.Combine(dir, VersionFile);
            return File.Exists(file) ? File.ReadAllText(file).Trim() : "";
        }

        // Remove (the Add-ons tab): VISE's files the record names, if they are as installed, never vise.ini, scripts or
        // mods. Null: no record (installed by hand: nothing is deleted); else the files left because they were changed.
        public static List<string> Remove(string larpExe)
        {
            string dir = Path.Combine(Path.GetDirectoryName(larpExe), "vise");
            return Addons.Remove(Path.Combine(dir, Addons.ViseRecord), dir, Addons.ViseKeeps, Path.Combine(dir, VersionFile));
        }

        public static string ButtonText(string installed) { return installed == null ? "VISE" : installed.Length == 0 ? "VISE (installed)" : "VISE " + installed; }

        static WebClient Web()
        {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
            WebClient web = new WebClient();
            web.Headers[HttpRequestHeader.UserAgent] = "larp-launcher";
            return web;
        }

        static string Sha(byte[] data)
        {
            using (SHA256 h = SHA256.Create()) return BitConverter.ToString(h.ComputeHash(data)).Replace("-", "");
        }

        // Downloads the bundle `zip`, checks it and unpacks VISE's files; the version installed. Throws with the reason on
        // any failure; everything is checked before the first file is written, and each is written beside the old one
        // and swapped in.
        static string Install(string larpExe, string zip, string zipSha)
        {
            byte[] zipBytes;
            using (WebClient web = Web()) zipBytes = Fetch.Bytes(web, Latest + zip, Fetch.ViseZipCap, zip);
            if (Sha(zipBytes) != zipSha) throw new InvalidDataException(zip + " doesn't match its checksum.");
            string dir = Path.Combine(Path.GetDirectoryName(larpExe), "vise"), top = zip.Substring(0, zip.Length - 4);
            List<KeyValuePair<string, byte[]>> files = new List<KeyValuePair<string, byte[]>>();
            bool core = false;
            long unpacked = 0;
            using (ZipArchive a = new ZipArchive(new MemoryStream(zipBytes), ZipArchiveMode.Read))
                foreach (ZipArchiveEntry e in a.Entries)
                {
                    bool keep;
                    string rel = Target(e.FullName, top, out keep);
                    if (rel == null) continue;
                    rel = Place(rel, r => File.Exists(Path.Combine(dir, r)));
                    string dest = Path.Combine(dir, rel);
                    if (!Fetch.Inside(dir, dest)) throw new InvalidDataException(zip + ": " + e.FullName + " would be written outside bin\\vise, so it is refused.");
                    if (keep && File.Exists(dest)) continue;
                    if (e.Length > (64 << 20)) throw new InvalidDataException(zip + ": " + e.FullName + " is too big.");
                    core |= rel.Equals("vise_core.dll", StringComparison.OrdinalIgnoreCase);
                    using (Stream s = e.Open())
                    using (MemoryStream m = new MemoryStream())
                    {
                        // The size the zip says is not trusted: what is read is counted (1.4 review).
                        long n = Fetch.Copy(s, m, Math.Min(64L << 20, Fetch.ViseUnpackCap - unpacked), zip + ": " + e.FullName);
                        unpacked += n;
                        files.Add(new KeyValuePair<string, byte[]>(dest, m.ToArray()));
                    }
                }
            if (!core) throw new InvalidDataException(zip + " has no vise_core.dll.");
            foreach (KeyValuePair<string, byte[]> f in files)
            {
                Directory.CreateDirectory(Path.GetDirectoryName(f.Key));
                string part = f.Key + ".download";
                File.WriteAllBytes(part, f.Value);
                if (File.Exists(f.Key)) File.Replace(part, f.Key, null); else File.Move(part, f.Key);
            }
            string version = Version(zip);
            File.WriteAllText(Path.Combine(dir, VersionFile), version + "\r\n");
            // The Add-ons tab's record (Verify, Remove): the files written, from bin\vise\.
            Addons.Write(Path.Combine(dir, Addons.ViseRecord), dir, files.ConvertAll(f => f.Key.Substring(dir.Length + 1)));
            return version;
        }

        // Runs `work` off the UI thread with the button off, then `done(result, error)` on it (nothing if the launcher
        // was closed meanwhile: an uncaught throw there would crash it).
        static void Background(Form owner, Control button, Func<string> work, Action<string, string> done)
        {
            button.Enabled = false;
            owner.UseWaitCursor = true;
            ThreadPool.QueueUserWorkItem(delegate
            {
                string result = null, error = null;
                try { result = work(); }
                catch (Exception ex) { error = ex.Message; }
                MethodInvoker finish = delegate
                {
                    owner.UseWaitCursor = false;
                    button.Enabled = true;
                    done(result, error);
                };
                try { if (!owner.IsDisposed) owner.BeginInvoke(finish); }
                catch (InvalidOperationException) { }
            });
        }

        // The button: asks GitHub for the newest version, offers it (an update, or the same one again), installs it off
        // the UI thread, then says what happened. installed(version) turns the VISE mods row on.
        public static void Get(Form owner, Control button, Action<string> installed)
        {
            string larp = Settings.LarpExe();
            if (larp == null) { Ask.Tell(owner, Title, "larp.exe isn't beside the launcher."); return; }
            string zip = null, zipSha = null;
            Background(owner, button, delegate
                {
                    string sums;
                    using (WebClient web = Web()) sums = web.DownloadString(Latest + "SHA256SUMS.txt");
                    if (!ParseSums(sums, out zip, out zipSha))
                        throw new InvalidDataException("the latest release's SHA256SUMS.txt doesn't list the Windows runner bundle.");
                    return Version(zip);
                },
                delegate(string latest, string error)
                {
                    if (error != null) { Ask.Tell(owner, Title, "Couldn't reach VISE's releases: " + error); return; }
                    string have = Installed(larp);
                    string ask = have == null ? "Download VISE " + latest + " from github.com/letilav0/VISE and install it in bin\\vise\\?"
                        : have == latest ? "VISE " + latest + " is installed, the newest. Install it again? Your vise.ini, scripts and mods are kept."
                        : "Update VISE " + (have.Length == 0 ? "" : have + " ") + "to " + latest + "? Your vise.ini, scripts and mods are kept.";
                    if (!Ask.Show(owner, new Question
                        {
                            Title = Title, Does = ask, Why = "It is someone else's script extender and mod loader (MIT licence), not part of larp.",
                            Changes = "VISE's files in bin\\vise\\, checked against the release's SHA256SUMS.txt; new plugins go into plugins\\.disabled\\, off until you turn each on (larp's keyboard and mouse stay in charge). The VISE mods switch turned on.",
                            Undo = "Add-ons > VISE > Remove (your vise.ini, scripts and mods stay).", Go = have == null ? "Install" : "Update", Stay = "Cancel"
                        }))
                        return;
                    if (CpuLevel.Running()) { Ask.Tell(owner, Title, "larp is running: close it first."); return; }
                    Background(owner, button, delegate { return Install(larp, zip, zipSha); }, delegate(string version, string failed)
                    {
                        if (failed != null) { Ask.Tell(owner, Title, "Couldn't install VISE: " + failed); return; }
                        button.Text = ButtonText(version);
                        installed(version);
                        Ask.Tell(owner, Title, "VISE " + version + " is installed in bin\\vise\\ and turned on. Its plugins start off: Manage VISE turns on each. Taken at the next start; "
                            + "F4 or Insert opens its menu in the game. Scripts go in bin\\vise\\scripts\\, file overrides in bin\\vise\\mods\\.");
                    });
                });
        }
    }
}
