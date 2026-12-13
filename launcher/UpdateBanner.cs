// The update banner at the top of the Play tab (1.4 test, owner 12-12, as vodka's): when the start's check (on by
// default; the Check for updates at start row or LARP_LAUNCHER_NO_UPDATE_CHECK=1 turn it off) or the small Check for
// updates link found a newer release: "dilih-stable X.Y is available", "Installed X · size · Checked against
// SHA256SUMS before install", Update & Restart and Later (hidden until a newer version than the one put off, launcher.ini
// update_later). Without a newer release (or put off) only the small line with this version and the link shows.
using System;
using System.Drawing;
using System.Globalization;
using System.Windows.Forms;

namespace Larp
{
    class UpdateBanner : Stack
    {
        public const string LaterKey = "update_later";

        public UpdateBanner() : base(Wash()) { Inset = 18; Gap = 8; }

        // The banner's two lines for release `r` over version `current`.
        public static string Title(Updates.Release r) { return "dilih-stable " + r.Version + " is available"; }

        public static string Detail(Updates.Release r, string current)
        {
            string line = "Installed " + current;
            if (r.ZipSize > 0) line += " · " + Bytes(r.ZipSize);
            return line + " · " + (r.SumsUrl != null ? "Checked against SHA256SUMS before install" : "No SHA256SUMS on GitHub: the update will be refused");
        }

        // "412 MB", "1.2 GB".
        public static string Bytes(long bytes)
        {
            double mb = bytes / (1024.0 * 1024.0);
            return mb >= 1024 ? (mb / 1024).ToString("0.0", CultureInfo.InvariantCulture) + " GB" : Math.Max(1, Math.Round(mb)).ToString("0", CultureInfo.InvariantCulture) + " MB";
        }

        // Whether the banner shows for `r`: newer than this one and not put off with Later (a later version shows again).
        public static bool Shows(Store s, Updates.Release r)
        {
            return r != null && Updates.Newer(r.Version, Updates.Current) && !Updates.Newer(s.Get(LaterKey, ""), r.Version) && s.Get(LaterKey, "") != r.Version;
        }

        // Orange: the accent's outline, 2 pixels, and a faint wash of it over the card.
        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(1, 1, Width - 3, Height - 3), Theme.S(14), Wash(), Theme.Accent);
            Theme.FillRound(e.Graphics, new Rectangle(2, 2, Width - 5, Height - 5), Theme.S(13), Wash(), Theme.Accent);
        }

        // The card's colour: the surface with 10% of the accent (text on it keeps 4.5:1, ThemeTests), plain in High contrast.
        public static Color Wash()
        {
            if (Theme.HighContrast) return Theme.Surface;
            Color s = Theme.Surface, a = Theme.Accent;
            return Color.FromArgb(s.R + (a.R - s.R) / 10, s.G + (a.G - s.G) / 10, s.B + (a.B - s.B) / 10);
        }
    }

    // The line in the banner's place without a banner: this version, small, and the Check for updates link after it.
    class VersionLine : Panel, IFlow
    {
        public readonly Label Text_;
        public readonly Button Link;

        public VersionLine(Label text, Button link)
        {
            BackColor = Color.Transparent;
            Text_ = text; Link = link;
            Controls.Add(text); Controls.Add(link);
        }

        public int Flow(int width)
        {
            int lw = ButtonRow.Natural(Link) + Theme.S(8), h = Math.Max(Text_.PreferredHeight, Link.Height);
            Text_.Location = new Point(0, (h - Text_.PreferredHeight) / 2);
            Link.SetBounds(Math.Min(width - lw, Text_.PreferredWidth + Theme.S(8)), (h - Link.Height) / 2, lw, Link.Height);
            Size = new Size(width, h);
            return h;
        }
    }
}
