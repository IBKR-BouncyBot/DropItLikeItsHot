// How the window's pages are laid out (1.4): each part is told its width and says its height, in the display's own
// pixels, so a page follows the window's size, the display's scaling and Windows' text size, and no text is cut off.
// Before 1.4 the window was a fixed 864 x 636 layout of a 96-DPI screen, scaled as a whole.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Windows.Forms;

namespace Larp
{
    // A part that lays itself out at a width and says how tall it is then.
    interface IFlow { int Flow(int width); }

    static class Flows
    {
        // A button's height at the scaling and text size now.
        public static int ButtonH { get { return Math.Max(Theme.S(32), Theme.Body.Height + Theme.S(14)); } }

        // Control `c` at (x, y), `w` wide (a label: wrapped there; a part with a fixed width: that, at most `w`); its height.
        public static int Place(Control c, int x, int y, int w)
        {
            c.Location = new Point(x, y);
            IFlow f = c as IFlow;
            if (f != null) return f.Flow(w);
            OptionsPanel rows = c as OptionsPanel;
            if (rows != null) { rows.Width = w; return rows.Height; }
            Label l = c as Label;
            if (l != null && l.AutoSize) { l.MaximumSize = new Size(w, 0); return l.PreferredSize.Height; }
            int fixedW;
            if (Widths.TryGetValue(c, out fixedW)) c.Width = Math.Min(fixedW, w); else c.Width = w;
            return c.Height;
        }

        // Parts that keep a width of their own (a button), in the display's pixels.
        public static readonly Dictionary<Control, int> Widths = new Dictionary<Control, int>();
    }

    // Parts one under the other, each as wide as the stack (less its inset), with a gap between.
    class Stack : Panel, IFlow
    {
        readonly HashSet<Control> hidden = new HashSet<Control>();
        public int Gap = 12, Inset;   // in pixels of a 96-DPI screen

        public Stack(Color back)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = back;
        }

        public void Add(params Control[] parts) { foreach (Control c in parts) Controls.Add(c); }

        // A part left out of the stack (and hidden) or put back.
        public void Show(Control c, bool on) { if (on) hidden.Remove(c); else hidden.Add(c); c.Visible = on; }
        public bool Showing(Control c) { return !hidden.Contains(c); }

        public virtual int Flow(int width)
        {
            int pad = Theme.S(Inset), gap = Theme.S(Gap), y = pad, inner = Math.Max(Theme.S(40), width - 2 * pad);
            bool any = false;
            foreach (Control c in Controls)
            {
                if (hidden.Contains(c)) continue;
                int h = Flows.Place(c, pad, y, inner);
                y += h + gap;
                any = true;
            }
            if (any) y -= gap;
            Size = new Size(width, y + pad);
            return Height;
        }
    }

    // A stack on a card: the rounded surface with its hairline, its parts inset.
    class CardStack : Stack
    {
        public CardStack() : base(Theme.Surface) { Inset = 20; }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(14), Theme.Surface, Theme.Border);
        }
    }

    // Buttons side by side, all of one width (the widest's text, at least `Min`), onto a new line where they do not fit.
    class ButtonRow : Panel, IFlow
    {
        public int Min = 150;   // in pixels of a 96-DPI screen
        public bool Same = true;
        readonly HashSet<Control> hidden = new HashSet<Control>();

        // A button left out of the row (and hidden) or put back.
        public void Show(Control c, bool on) { if (on) hidden.Remove(c); else hidden.Add(c); c.Visible = on; }
        public bool Showing(Control c) { return !hidden.Contains(c); }

        public ButtonRow() { BackColor = Color.Transparent; }

        public static int Natural(Button b) { return TextRenderer.MeasureText(b.Text, b.Font).Width + Theme.S(32); }

        public int Flow(int width)
        {
            int widest = Theme.S(Min);
            foreach (Control c in Controls) { if (hidden.Contains(c)) continue; Button b = c as Button; if (b != null) widest = Math.Max(widest, Natural(b)); else widest = Math.Max(widest, c.Width); }
            widest = Math.Min(widest, width);
            int x = 0, y = 0, h = Flows.ButtonH, gap = Theme.S(8), line = 0;
            foreach (Control c in Controls)
            {
                if (hidden.Contains(c)) continue;
                Button b = c as Button;
                int w = Same && b != null ? widest : b != null ? Math.Min(width, Math.Max(Theme.S(Min), Natural(b))) : Math.Min(width, c.Width);
                int ch = b != null ? h : c.Height;
                if (x > 0 && x + w > width) { x = 0; y += line + gap; line = 0; }
                c.SetBounds(x, y, w, ch);
                x += w + gap;
                line = Math.Max(line, ch);
            }
            Size = new Size(width, y + line);
            return Height;
        }
    }

    // Two parts side by side on a wide window (Add-ons' cards, Saves' lists), else one under the other.
    class Columns : Panel, IFlow
    {
        public int MinPair = 900;   // in pixels of a 96-DPI screen: below this width, one under the other
        public bool Paired { get; private set; }

        public Columns() { BackColor = Color.Transparent; }

        public int Flow(int width)
        {
            int gap = Theme.S(16);
            Paired = width >= Theme.S(MinPair) && Controls.Count == 2;
            int y = 0, h = 0;
            if (Paired)
            {
                int half = (width - gap) / 2;
                h = Math.Max(Flows.Place(Controls[0], 0, 0, half), Flows.Place(Controls[1], half + gap, 0, width - half - gap));
                // The shorter one as tall as the other, so the cards line up.
                foreach (Control c in Controls) if (c.Height < h) c.Height = h;
            }
            else
            {
                foreach (Control c in Controls) { y += Flows.Place(c, 0, y, width) + gap; }
                h = Math.Max(0, y - gap);
            }
            Size = new Size(width, h);
            return Height;
        }
    }

    // A line of the Play and System pages: a name, its value (wrapped), an optional tag (OK / Warning / Problem) and a
    // button of the one width every such line's button has.
    class StatusLine : Panel, IFlow
    {
        public readonly Label Head, Value;
        public readonly Button Action;
        public string TagText;   // "OK", "Warning", "Problem" or null
        public bool Shown = true;   // the button shown (Action.Visible is false while the page is hidden)
        public int ButtonPx;        // the button's width in the display's pixels, as its card gives every line (0: its own)
        public Color TagColor;
        public static int ButtonW = 170;   // in pixels of a 96-DPI screen; the window widens it to its widest text

        public StatusLine(string name, Button action)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Color.Transparent;
            Head = Theme.Label(name, Theme.Body, Theme.Text);
            Value = Theme.Label("", Theme.Small, Theme.Dim);
            Action = action;
            Controls.Add(Head);
            Controls.Add(Value);
            if (action != null) Controls.Add(action);
        }

        int TagW { get { return TagText == null ? 0 : TextRenderer.MeasureText("Problem", Theme.Figures).Width + Theme.S(16); } }

        public int Flow(int width)
        {
            if (Action != null) Action.Visible = Shown;
            int bw = Action != null && Shown ? Math.Min(width / 3, ButtonPx > 0 ? ButtonPx : Math.Max(Theme.S(ButtonW), ButtonRow.Natural(Action))) : 0;
            int nameW = Math.Min(width / 3, Math.Max(Theme.S(150), (int)(Theme.S(150) * Scaling.Text * 0.9f)));
            int tag = TagW, gap = Theme.S(12);
            int valueW = Math.Max(Theme.S(60), width - nameW - tag - bw - (bw > 0 ? gap : 0) - gap);
            Head.MaximumSize = new Size(nameW - gap, 0);
            Value.MaximumSize = new Size(valueW, 0);
            int h = Math.Max(Flows.ButtonH, Math.Max(Head.PreferredSize.Height, Value.PreferredSize.Height));
            Head.Location = new Point(0, (h - Head.PreferredSize.Height) / 2);
            Value.Location = new Point(nameW + tag, (h - Value.PreferredSize.Height) / 2);
            if (bw > 0) Action.SetBounds(width - bw, (h - Flows.ButtonH) / 2, bw, Flows.ButtonH);
            Size = new Size(width, h);
            Invalidate();
            return h;
        }

        // The tag, a rounded box before the value.
        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            if (TagText == null) return;
            int nameW = Value.Left - TagW, th = Theme.Figures.Height + Theme.S(6);
            Rectangle r = new Rectangle(nameW, (Height - th) / 2, TagW - Theme.S(10), th);
            Theme.FillRound(e.Graphics, r, Theme.S(6), Theme.Mix(Theme.Surface, TagColor, Theme.HighContrast ? 0 : 0.16), TagColor);
            TextRenderer.DrawText(e.Graphics, TagText, Theme.Figures, r, TagColor, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPrefix | TextFormatFlags.SingleLine);
        }
    }

    // A card of status lines whose buttons are all one size: the widest text's.
    class StatusCard : CardStack
    {
        public override int Flow(int width)
        {
            int widest = Theme.S(StatusLine.ButtonW);
            foreach (Control c in Controls) { StatusLine l = c as StatusLine; if (l != null && l.Action != null && l.Shown) widest = Math.Max(widest, ButtonRow.Natural(l.Action)); }
            foreach (Control c in Controls) { StatusLine l = c as StatusLine; if (l != null) l.ButtonPx = widest; }
            return base.Flow(width);
        }
    }

    // The Settings tab's pages, as chips across its top: the one shown lit.
    class Chip : Control
    {
        bool hover, current;
        public event EventHandler Picked;

        public Chip(string text)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            Text = text; Font = Theme.Body; TabStop = true; Cursor = Cursors.Hand;
            AccessibleName = text; AccessibleRole = AccessibleRole.PushButton;
            Size = new Size(TextRenderer.MeasureText(text, Font).Width + Theme.S(28), Flows.ButtonH);
        }

        public bool Current { get { return current; } set { current = value; Invalidate(); } }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnMouseDown(MouseEventArgs e) { if (e.Button == MouseButtons.Left && Picked != null) Picked(this, e); base.OnMouseDown(e); }
        protected override void OnKeyDown(KeyEventArgs e) { if ((e.KeyCode == Keys.Enter || e.KeyCode == Keys.Space) && Picked != null) Picked(this, e); base.OnKeyDown(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Rectangle box = new Rectangle(0, 0, Width - 1, Height - 1);
            if (current) Theme.FillPicked(g, box, Theme.S(8));
            else Theme.FillRound(g, box, Theme.S(8), hover ? Theme.Raised : behind, Theme.Edge);
            if (current && Theme.HighContrast) Theme.FillRound(g, box, Theme.S(8), Color.Empty, Theme.Accent);
            if (Focused && ShowFocusCues) Theme.FillRound(g, Rectangle.Inflate(box, -Theme.S(2), -Theme.S(2)), Theme.S(6), Color.Empty, Theme.Accent);
            TextRenderer.DrawText(g, Text, Font, box, current || hover ? Theme.Text : Theme.Dim, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
        }
    }

    // Tabs as words with an accent line under the one shown (the Settings tab's pages, the Console's filters).
    class UnderTabs : Control, IFlow
    {
        readonly List<string> names = new List<string>();
        int current, hover = -1;
        public event Action<string> Picked;
        public bool Large;   // the Settings tab's strip: the body face; else the small one

        public UnderTabs(params string[] tabs)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            names.AddRange(tabs);
            TabStop = true;
            Cursor = Cursors.Hand;
        }

        public string Current { get { return names[current]; } set { int at = names.IndexOf(value); if (at >= 0 && at != current) { current = at; Invalidate(); AccessibilityNotifyClients(AccessibleEvents.ValueChange, -1); } } }

        // For screen readers: a strip of tabs (AccessibleName set where it is made) and the one shown; the arrow keys move.
        protected override AccessibleObject CreateAccessibilityInstance() { return new Spoken(this, AccessibleRole.PageTabList, delegate { return names[current]; }); }

        Font Face { get { return Large ? Theme.Body : Theme.Small; } }
        int squeeze;   // the room between words taken back when the strip is wider than its place
        int Gap { get { return Math.Max(Theme.S(4), Theme.S(Large ? 18 : 16) - squeeze); } }

        // Each tab's box, left to right.
        List<Rectangle> Boxes()
        {
            List<Rectangle> boxes = new List<Rectangle>();
            int x = 0;
            foreach (string n in names)
            {
                int w = TextRenderer.MeasureText(n, Face).Width + 2 * Gap;
                boxes.Add(new Rectangle(x, 0, w, Height));
                x += w;
            }
            return boxes;
        }

        // The natural width: every tab on one line.
        public int Natural { get { int x = 0; foreach (string n in names) x += TextRenderer.MeasureText(n, Face).Width + 2 * Gap; return x; } }

        public int Flow(int width)
        {
            squeeze = 0;
            int over = Natural - width;
            if (over > 0) squeeze = (over + 2 * names.Count - 1) / (2 * names.Count);
            Size = new Size(Math.Min(width, Math.Max(Natural, Theme.S(40))), Face.Height + Theme.S(Large ? 24 : 18));
            return Height;
        }

        int At(Point p) { List<Rectangle> b = Boxes(); for (int i = 0; i < b.Count; i++) if (b[i].Contains(p)) return i; return -1; }

        void Pick(int at)
        {
            if (at < 0 || at >= names.Count) return;
            current = at;
            Invalidate();
            AccessibilityNotifyClients(AccessibleEvents.ValueChange, -1);
            if (Picked != null) Picked(names[at]);
        }

        protected override void OnMouseDown(MouseEventArgs e) { if (e.Button == MouseButtons.Left) Pick(At(e.Location)); base.OnMouseDown(e); }
        protected override void OnMouseMove(MouseEventArgs e) { int at = At(e.Location); if (at != hover) { hover = at; Invalidate(); } base.OnMouseMove(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = -1; Invalidate(); base.OnMouseLeave(e); }
        protected override bool IsInputKey(Keys key) { return key == Keys.Left || key == Keys.Right || base.IsInputKey(key); }
        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Left) Pick(Math.Max(0, current - 1));
            else if (e.KeyCode == Keys.Right) Pick(Math.Min(names.Count - 1, current + 1));
            base.OnKeyDown(e);
        }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(Theme.Behind(Parent));
            List<Rectangle> boxes = Boxes();
            int line = Math.Max(2, Theme.S(3));
            for (int i = 0; i < boxes.Count; i++)
            {
                Rectangle r = boxes[i];
                bool on = i == current;
                TextRenderer.DrawText(g, names[i], Face, new Rectangle(r.X, 0, r.Width, Height - line), on || i == hover ? Theme.Text : Theme.Dim,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
                if (on) using (SolidBrush b = new SolidBrush(Theme.Accent)) g.FillRectangle(b, r.X + Theme.S(8), Height - line, r.Width - Theme.S(16), line);
                if (on && Focused && ShowFocusCues) Theme.FillRound(g, Rectangle.Inflate(new Rectangle(r.X, 0, r.Width, Height - line), -Theme.S(2), -Theme.S(2)), Theme.S(6), Color.Empty, Theme.Accent);
            }
        }
    }

    // A page's head on the Settings tab: its title, a word of what it is set to beside it, dimmer, and a button at the
    // right (Reset tab).
    class PageHead : Panel, IFlow
    {
        public readonly Label Title, Hint;
        public readonly Button Action;

        public PageHead(string title, Button action)
        {
            BackColor = Color.Transparent;
            Title = Theme.Label(title, Theme.Title, Theme.Text);
            Hint = Theme.Label("", Theme.Title, Theme.Faint);
            Action = action;
            Controls.Add(Title);
            Controls.Add(Hint);
            if (action != null) Controls.Add(action);
        }

        public int Flow(int width)
        {
            int bw = Action == null ? 0 : ButtonRow.Natural(Action);
            int h = Math.Max(Title.PreferredHeight, Flows.ButtonH);
            Title.Location = new Point(-Theme.S(2), (h - Title.PreferredHeight) / 2);
            Hint.Location = new Point(Title.Left + Title.PreferredWidth + Theme.S(12), Title.Top);
            Hint.Visible = Hint.Text.Length > 0 && Hint.Right < width - bw - Theme.S(8);
            if (Action != null) Action.SetBounds(width - bw, (h - Flows.ButtonH) / 2, bw, Flows.ButtonH);
            Size = new Size(width, h);
            return h;
        }
    }

    // A name in the labels' column and a part beside it (Further switches' box, Owned add-ons' field, a check box).
    class LabeledLine : Panel, IFlow
    {
        public readonly Label Head;
        public readonly Control Part;

        public LabeledLine(string name, Control part)
        {
            BackColor = Color.Transparent;
            Head = Theme.Label(name, Theme.Body, Theme.Text);
            Part = part;
            Controls.Add(Head);
            Controls.Add(part);
        }

        public int Flow(int width)
        {
            int labelW = OptionsPanel.LabelW(width), h;
            if (Part is IFlow) { h = Flows.Place(Part, labelW, 0, width - labelW); }
            else { h = OptionsPanel.H; Part.SetBounds(labelW, 0, width - labelW, h); }
            Head.MaximumSize = new Size(labelW - Theme.S(OptionsPanel.DotWidth), 0);
            Head.Location = new Point(0, (OptionsPanel.H - Head.PreferredSize.Height) / 2);
            Size = new Size(width, Math.Max(h, Head.PreferredSize.Height));
            return Height;
        }
    }

    // A line of a status list: a coloured dot, its text, and a button at the right (of the one width the list gives
    // every line's button).
    class DotLine : Panel, IFlow
    {
        public readonly Label Text_;
        public readonly Button Action;
        public Color Dot = Color.Empty;   // Empty: no dot (the PC's line)
        public int ButtonPx;

        public DotLine(Button action)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Color.Transparent;
            Text_ = Theme.Label("", Theme.Body, Theme.Text);
            Action = action;
            Controls.Add(Text_);
            if (action != null) Controls.Add(action);
        }

        public int Flow(int width)
        {
            int bw = Action == null ? 0 : ButtonPx > 0 ? ButtonPx : ButtonRow.Natural(Action), gap = Theme.S(16), x = Dot.IsEmpty ? 0 : Theme.S(22);
            Text_.MaximumSize = new Size(Math.Max(Theme.S(60), width - x - (bw > 0 ? bw + gap : 0)), 0);
            int h = Math.Max(Text_.PreferredSize.Height, Action == null ? 0 : Flows.ButtonH);
            h = Math.Max(h, Theme.S(28));
            Text_.Location = new Point(x, (h - Text_.PreferredSize.Height) / 2);
            if (Action != null) Action.SetBounds(width - bw, (h - Flows.ButtonH) / 2, bw, Flows.ButtonH);
            Size = new Size(width, h);
            Invalidate();
            return h;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            if (Dot.IsEmpty) return;
            int r = Math.Max(2, Theme.S(3));
            System.Drawing.Drawing2D.SmoothingMode was = e.Graphics.SmoothingMode;
            e.Graphics.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            using (SolidBrush b = new SolidBrush(Dot)) e.Graphics.FillEllipse(b, Theme.S(2), Text_.Top + Text_.PreferredSize.Height / 2 - r, 2 * r, 2 * r);
            e.Graphics.SmoothingMode = was;
        }
    }

    // A card of dot lines whose buttons are all one size: the widest text's.
    class DotCard : CardStack
    {
        public override int Flow(int width)
        {
            int widest = Theme.S(150);
            foreach (Control c in Controls) { DotLine l = c as DotLine; if (l != null && l.Action != null) widest = Math.Max(widest, ButtonRow.Natural(l.Action)); }
            foreach (Control c in Controls) { DotLine l = c as DotLine; if (l != null) l.ButtonPx = widest; }
            return base.Flow(width);
        }
    }

    // A list of words one under the other, the one picked lit with the accent's line under it (the key editor's
    // situations).
    class UnderList : Control, IFlow
    {
        readonly string[] names;
        int current, hover = -1;
        public event Action<string> Picked;

        public UnderList(string[] names)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            this.names = names;
            TabStop = true; Cursor = Cursors.Hand;
        }

        int Step { get { return Theme.Body.Height + Theme.S(20); } }

        public string Current { get { return names[current]; } set { int at = Array.IndexOf(names, value); if (at >= 0) { current = at; Invalidate(); } } }

        // For screen readers: a list (AccessibleName set where it is made) and the entry picked.
        protected override AccessibleObject CreateAccessibilityInstance() { return new Spoken(this, AccessibleRole.List, delegate { return names[current]; }); }

        public int Flow(int width) { Size = new Size(width, names.Length * Step); return Height; }

        void Pick(int at) { if (at < 0 || at >= names.Length) return; current = at; Invalidate(); AccessibilityNotifyClients(AccessibleEvents.ValueChange, -1); if (Picked != null) Picked(names[at]); }

        protected override void OnMouseDown(MouseEventArgs e) { if (e.Button == MouseButtons.Left) Pick(e.Y / Step); base.OnMouseDown(e); }
        protected override void OnMouseMove(MouseEventArgs e) { int at = e.Y / Step; if (at != hover) { hover = at; Invalidate(); } base.OnMouseMove(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = -1; Invalidate(); base.OnMouseLeave(e); }
        protected override bool IsInputKey(Keys key) { return key == Keys.Up || key == Keys.Down || base.IsInputKey(key); }
        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Up) Pick(Math.Max(0, current - 1));
            else if (e.KeyCode == Keys.Down) Pick(Math.Min(names.Length - 1, current + 1));
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(Theme.Behind(Parent));
            int line = Math.Max(2, Theme.S(3));
            for (int i = 0; i < names.Length; i++)
            {
                Rectangle r = new Rectangle(0, i * Step, Width, Step);
                bool on = i == current;
                TextRenderer.DrawText(g, names[i], Theme.Body, r, on || i == hover ? Theme.Text : Theme.Dim, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
                if (on) using (SolidBrush b = new SolidBrush(Theme.Accent)) g.FillRectangle(b, Theme.S(10), r.Bottom - line - Theme.S(2), Width - Theme.S(20), line);
            }
        }
    }

    // A window that the screenshots (MainForm.Quiet) show without activating it: never takes the focus from the game.
    class QuietForm : Form
    {
        protected override bool ShowWithoutActivation { get { return MainForm.Quiet; } }
    }
}

