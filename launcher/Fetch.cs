// What the updater and VISE's Install take from the network, held to limits (1.4 security review): a download and
// what is unpacked from it stop at a byte cap, a file goes only inside the folder it is unpacked into, a path part
// Windows would change (a trailing dot or space) is refused, and a release's links must be exactly the repository's
// own download links for that release's tag.
using System;
using System.IO;
using System.Net;

namespace Larp
{
    static class Fetch
    {
        // The update's zip (the package is about 0.5 GB) and what it unpacks to; VISE's zip and what it unpacks to.
        public const long UpdateZipCap = 2L << 30, UpdateUnpackCap = 6L << 30;
        public const long ViseZipCap = 64L << 20, ViseUnpackCap = 256L << 20;

        // `from` copied into `to`, at most `cap` bytes; more throws (`what` names it). The bytes copied.
        public static long Copy(Stream from, Stream to, long cap, string what)
        {
            byte[] buf = new byte[81920];
            long total = 0;
            int n;
            while ((n = from.Read(buf, 0, buf.Length)) > 0)
            {
                total += n;
                if (total > cap) throw new InvalidDataException(what + " is bigger than " + (cap >> 20) + " MB, so it is refused.");
                to.Write(buf, 0, n);
            }
            return total;
        }

        // `url` downloaded into `file` (made anew), at most `cap` bytes.
        public static void Download(WebClient web, string url, string file, long cap, string what)
        {
            using (Stream s = web.OpenRead(url))
            using (FileStream o = new FileStream(file, FileMode.Create, FileAccess.Write, FileShare.None)) Copy(s, o, cap, what);
        }

        // `url`'s bytes, at most `cap`.
        public static byte[] Bytes(WebClient web, string url, long cap, string what)
        {
            using (Stream s = web.OpenRead(url))
            using (MemoryStream m = new MemoryStream())
            {
                Copy(s, m, cap, what);
                return m.ToArray();
            }
        }

        // A path part Windows would not keep as written: it drops a trailing dot or space ("bin." is "bin").
        public static bool Changed(string part)
        {
            return part.Length > 0 && (part[part.Length - 1] == '.' || part[part.Length - 1] == ' ');
        }

        // Whether `path` is inside folder `root` once both are full paths (not the folder itself).
        public static bool Inside(string root, string path)
        {
            string r = Path.GetFullPath(root).TrimEnd('\\') + "\\";
            return Path.GetFullPath(path).StartsWith(r, StringComparison.OrdinalIgnoreCase);
        }

        // The file name of `url` when it is exactly https://github.com/<repo>/releases/download/<tag>/<name> (no user,
        // port, query or fragment; the tag the release's own), else null.
        public static string ReleaseAsset(string url, string repo, string tag)
        {
            Uri u;
            if (url == null || !Uri.TryCreate(url, UriKind.Absolute, out u)) return null;
            if (u.Scheme != Uri.UriSchemeHttps || !u.Host.Equals("github.com", StringComparison.OrdinalIgnoreCase) || !u.IsDefaultPort) return null;
            if (u.UserInfo.Length > 0 || u.Query.Length > 0 || u.Fragment.Length > 0) return null;
            string[] s = u.AbsolutePath.Split('/');
            // "", owner, repo, "releases", "download", tag, name
            if (s.Length != 7 || s[0].Length != 0) return null;
            string[] want = repo.Split('/');
            if (want.Length != 2 || !s[1].Equals(want[0], StringComparison.OrdinalIgnoreCase) || !s[2].Equals(want[1], StringComparison.OrdinalIgnoreCase)) return null;
            if (s[3] != "releases" || s[4] != "download" || Uri.UnescapeDataString(s[5]) != tag) return null;
            string name = Uri.UnescapeDataString(s[6]);
            return name.Length == 0 || name.IndexOfAny(new char[] { '/', '\\' }) >= 0 ? null : name;
        }
    }
}
