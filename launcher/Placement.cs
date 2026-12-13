// Ported from Nipeno's launcher 1.3.4 PR (PR #2, Placement.cs); 1.4 uses Restore and Save, and its own first size.
// Where the launcher's window opens and how big: the layout's own size at the display's scaling and Windows' text size,
// never more than 85% of the working area (the taskbar left out) of the display with the mouse, centred there. Smaller
// than the layout, the tabs scroll. The last size, place and maximised state are kept in launcher.ini ("window":
// x,y,width,height with the width and height in pixels of a 96-DPI layout, so a display of another scaling keeps the
// size the player saw; "window_max": 1) and used again while they are on a connected display, held to it: a window
// partly off the display, or larger than it, is moved and shrunk onto it (1.4 layout pass; it was dropped).
using System;
using System.Drawing;
using System.Globalization;

namespace Larp
{
    static class Placement
    {
        public const string Key = "window", MaxKey = "window_max";
        public const double Share = 0.85;

        // The default: `want` (the layout's size, scaled) held to 85% of `work`, and never under `min` where it fits;
        // centred on `work`.
        public static Rectangle Default(Rectangle work, Size want, Size min)
        {
            int w = Math.Min(want.Width, (int)(work.Width * Share)), h = Math.Min(want.Height, (int)(work.Height * Share));
            w = Math.Min(Math.Max(w, min.Width), work.Width);
            h = Math.Min(Math.Max(h, min.Height), work.Height);
            return new Rectangle(work.X + (work.Width - w) / 2, work.Y + (work.Height - h) / 2, w, h);
        }

        // launcher.ini's text for a window at `bounds` (scaled by `k` from the 96-DPI layout).
        public static string Save(Rectangle bounds, float k)
        {
            return string.Format(CultureInfo.InvariantCulture, "{0},{1},{2},{3}", bounds.X, bounds.Y,
                (int)Math.Round(bounds.Width / k), (int)Math.Round(bounds.Height / k));
        }

        // The saved place at scale `k`, held to the working area (of `works`, each display's) it overlaps most and to
        // at least `min`; null when it is on none of them or not a place.
        public static Rectangle? Restore(string saved, float k, Rectangle[] works, Size min)
        {
            string[] p = (saved ?? "").Split(',');
            int x, y, w, h;
            if (p.Length != 4 || !int.TryParse(p[0], NumberStyles.Integer, CultureInfo.InvariantCulture, out x) || !int.TryParse(p[1], NumberStyles.Integer, CultureInfo.InvariantCulture, out y)
                || !int.TryParse(p[2], NumberStyles.Integer, CultureInfo.InvariantCulture, out w) || !int.TryParse(p[3], NumberStyles.Integer, CultureInfo.InvariantCulture, out h))
                return null;
            Rectangle r = new Rectangle(x, y, (int)Math.Round(w * k), (int)Math.Round(h * k));
            Rectangle? best = null;
            long most = 0;
            foreach (Rectangle work in works)
            {
                Rectangle both = Rectangle.Intersect(work, r);
                long area = (long)both.Width * both.Height;
                if (area > most) { most = area; best = work; }
            }
            if (best == null) return null;
            Rectangle on = best.Value;
            int cw = Math.Min(Math.Max(r.Width, min.Width), on.Width), ch = Math.Min(Math.Max(r.Height, min.Height), on.Height);
            int cx = Math.Max(on.Left, Math.Min(r.X, on.Right - cw)), cy = Math.Max(on.Top, Math.Min(r.Y, on.Bottom - ch));
            return new Rectangle(cx, cy, cw, ch);
        }
    }
}
