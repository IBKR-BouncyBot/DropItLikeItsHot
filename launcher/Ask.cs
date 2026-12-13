// The launcher's pop-ups in its own dark style (1.4): what the action does, why, what changes, whether it needs
// administrator rights or a restart, and how to undo it; details folded away; the button names the action. In place
// of Windows' message boxes, which ignored the launcher's look and said "Yes" / "No".
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Windows.Forms;

namespace Larp
{
    // A question before an action. Only Does and Go are needed; the others are shown when given.
    class Question
    {
        public string Title = "dilih-stable " + MainForm.Version;
        public string Does;      // what the action does
        public string Why;       // why it is offered
        public string Changes;   // what changes on this PC
        public bool Admin;       // Windows asks for administrator rights
        public bool Restart;     // takes effect after Windows restarts
        public bool RestartLauncher;   // the launcher restarts
        public string Undo;      // how to undo it
        public string Details;   // folded away: the rest
        public string Go = "OK";         // the action's own name ("Set shader heap")
        public string Stay = "Cancel";
        public bool Warning;     // a risky action: the button is not the default (Enter keeps)
        public int Cancel = -1;  // the button Esc presses (Choose's index; -1: the last one, a Question's Stay)

        // What changes, a bullet a line.
        public List<string> ChangeList()
        {
            List<string> l = new List<string>();
            foreach (string c in (Changes ?? "").Split('\n')) if (c.Trim().Length > 0) l.Add(c.Trim());
            return l;
        }

        // The facts line under the changes: "Admin: no · Restart: no · Undo: ...". Only parts that were given or that
        // say something (admin and restart always, for an action that changes this PC).
        public string Facts()
        {
            List<string> parts = new List<string>();
            if (Changes != null)
            {
                parts.Add("Admin: " + (Admin ? "yes, Windows asks once" : "no"));
                parts.Add("Restart: " + (Restart ? "yes, of Windows" : RestartLauncher ? "the launcher restarts" : "no"));
            }
            if (!string.IsNullOrEmpty(Undo)) parts.Add("Undo: " + Undo);
            return string.Join("  ·  ", parts.ToArray());
        }
    }

    static class Ask
    {
        // Answers instead of a window (the launcher tests; the screenshots): null shows the window.
        public static Func<Question, bool> Answer;
        // What the tests saw last.
        public static Question Last;

        // The question as a window; true: the action's button was pressed.
        // The screenshots (Shots): the window made and handed over instead of shown.
        public static Action<Form> Preview;

        public static bool Show(IWin32Window owner, Question q)
        {
            Last = q;
            if (Preview != null) { using (AskForm f = new AskForm(q, new string[] { q.Go, q.Stay })) Preview(f); return false; }
            if (Answer != null) return Answer(q);
            using (AskForm f = new AskForm(q, new string[] { q.Go, q.Stay }))
            {
                f.ShowDialog(owner);
                return f.Answer == 0;
            }
        }

        // A message with one OK button.
        public static void Tell(IWin32Window owner, string title, string text)
        {
            Question q = new Question { Title = title, Does = text, Go = "OK", Stay = null };
            Last = q;
            if (Answer != null) { Answer(q); return; }
            using (AskForm f = new AskForm(q, new string[] { "OK" })) f.ShowDialog(owner);
        }

        // A question with buttons of its own: the index of the one pressed (-1: closed). The first is the default; Esc
        // presses the last (or Choose's `cancel`).
        public static int Choose(IWin32Window owner, string title, string text, params string[] buttons) { return Choose(owner, title, text, -1, buttons); }

        public static int Choose(IWin32Window owner, string title, string text, int cancel, params string[] buttons)
        {
            Question q = new Question { Title = title, Does = text, Go = buttons[0], Cancel = cancel };
            Last = q;
            if (Answer != null) return Answer(q) ? 0 : -1;
            using (AskForm f = new AskForm(q, buttons))
            {
                f.ShowDialog(owner);
                return f.Answer;
            }
        }
    }

    // The window of a Question (1.4, as the reference design has it): an accent mark and the title; what happens in plain
    // words, then why (dimmer); "What changes" with a bullet each; "Admin · Restart · Undo"; Details folded away (the exact
    // change); Cancel and the action's own button. Laid out in the display's pixels for its text.
    class AskForm : QuietForm
    {
        public int Answer = -1;
        readonly Label head, does, why, changesHead, changes, facts, details;
        readonly Button more;
        readonly List<Button> buttons = new List<Button>();
        bool open;

        public AskForm(Question q, string[] names)
        {
            Text = q.Title;
            AccessibleName = q.Title; AccessibleDescription = q.Does;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false; MinimizeBox = false; ShowInTaskbar = false;
            StartPosition = FormStartPosition.CenterParent;
            BackColor = Theme.Base;
            AutoScaleMode = AutoScaleMode.None;
            Icon mark = Theme.AppIcon();
            if (mark != null) Icon = mark;
            head = Theme.Label(q.Title, Theme.Brand, Theme.Text);
            does = Theme.Label(q.Does ?? "", Theme.Body, Theme.Text);
            why = Theme.Label(q.Why ?? "", Theme.Body, Theme.Dim);
            changesHead = Theme.Label("What changes", Theme.Small, Theme.Faint);
            List<string> list = q.ChangeList();
            changes = Theme.Label(list.Count == 0 ? "" : "•  " + string.Join("\n•  ", list.ToArray()), Theme.Body, Theme.Text);
            facts = Theme.Label(q.Facts(), Theme.Small, Theme.Dim);
            details = Theme.Label(q.Details ?? "", Theme.Mono, Theme.Dim);
            details.BackColor = Theme.Deep;
            details.Padding = new Padding(Theme.S(8));
            more = Theme.FoldButton("Details");
            more.Click += delegate { open = !open; Arrange(); };
            for (int n = 0; n < names.Length; n++)
            {
                if (names[n] == null) continue;
                Button b = Theme.Button(names[n], n == 0 && !q.Warning ? ButtonKind.Primary : ButtonKind.Secondary);
                int at = n;
                b.Click += delegate { Answer = at; Close(); };
                buttons.Add(b);
            }
            Controls.AddRange(new Control[] { head, does, why, changesHead, changes, facts, more, details });
            // The action's button rightmost: the buttons are laid out right to left from the first.
            foreach (Button b in buttons) Controls.Add(b);
            if (buttons.Count > 0) { AcceptButton = q.Warning && buttons.Count > 1 ? buttons[1] : buttons[0]; CancelButton = q.Cancel >= 0 && q.Cancel < buttons.Count ? buttons[q.Cancel] : buttons[buttons.Count - 1]; }
            // The answer's buttons first in the Tab order and in focus (Enter presses the default, not Details).
            for (int n = 0; n < buttons.Count; n++) buttons[n].TabIndex = n;
            more.TabIndex = buttons.Count;
            if (AcceptButton != null) ActiveControl = (Control)AcceptButton;
            Arrange();
        }

        protected override void OnHandleCreated(EventArgs e) { base.OnHandleCreated(e); Theme.DarkFrame(Handle); }

        // The accent mark before the title.
        protected override void OnPaint(PaintEventArgs e)
        {
            base.OnPaint(e);
            using (SolidBrush b = new SolidBrush(Theme.Accent)) e.Graphics.FillRectangle(b, head.Left - Theme.S(14), head.Top + Theme.S(2), Math.Max(2, Theme.S(4)), head.PreferredHeight - Theme.S(4));
        }

        void Arrange()
        {
            int pad = Theme.S(26), w = Theme.S(420), y = Theme.S(16);
            Action<Label, int> put = delegate(Label l, int after)
            {
                bool on = l.Text.Length > 0;
                l.Visible = on;
                if (!on) return;
                l.MaximumSize = new Size(w, 0);
                l.Location = new Point(pad, y);
                y += l.PreferredSize.Height + after;
            };
            head.Location = new Point(pad + Theme.S(14), y);
            y += head.PreferredHeight + Theme.S(10);
            put(does, Theme.S(10));
            put(why, Theme.S(14));
            bool any = changes.Text.Length > 0;
            changesHead.Visible = any;
            if (any) put(changesHead, Theme.S(6));
            put(changes, Theme.S(10));
            put(facts, Theme.S(12));
            y += Theme.S(6);
            int x = pad + w, bh = Math.Max(Theme.S(34), Theme.Body.Height + Theme.S(16));
            // The first name is the action: rightmost; Cancel left of it.
            for (int n = 0; n < buttons.Count; n++)
            {
                int bw = Math.Max(Theme.S(96), TextRenderer.MeasureText(buttons[n].Text, buttons[n].Font).Width + Theme.S(40));
                x -= bw;
                buttons[n].SetBounds(x, y, bw, bh);
                x -= Theme.S(8);
            }
            bool folded = details.Text.Length > 0;
            more.Visible = folded;
            Theme.Fold(more, open ? "Details ▾" : "Details ▸", open);
            more.Location = new Point(pad - Theme.S(4), y + (bh - more.Height) / 2);
            y += bh + Theme.S(12);
            bool unfolded = open && folded;
            details.Visible = unfolded;
            if (unfolded)
            {
                details.AutoSize = false;
                details.MaximumSize = Size.Empty;
                Size need = TextRenderer.MeasureText(details.Text, details.Font, new Size(w - Theme.S(16), 0), TextFormatFlags.WordBreak);
                details.SetBounds(pad, y, w, need.Height + Theme.S(16));
                y += details.Height + Theme.S(12);
            }
            ClientSize = new Size(w + 2 * pad, y + Theme.S(8));
            Invalidate();
        }
    }
}
