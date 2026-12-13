// The Console tab (1.4): larp's newest log in a darker panel, as the game writes it: All, Warnings or Errors, a search
// box (only the lines with the words) and Follow (keeps to the end while the log grows). With no log yet it says so.
// Under it Open logs folder and Save a bug report.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Text;
using System.Windows.Forms;

namespace Larp
{
    // The log's panel: a darker card holding the log's text, or the empty state; as tall as the room the window leaves.
    class LogPanel : Panel, IFlow
    {
        public readonly RichTextBox Text_ = new RichTextBox();
        public readonly Label Empty;
        public Func<int> Room;   // the height the window leaves for it

        public LogPanel()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.Deep;
            Text_.AccessibleName = "larp's log";
            Text_.ReadOnly = true; Text_.BorderStyle = BorderStyle.None; Text_.BackColor = Theme.Deep; Text_.ForeColor = Theme.Text;
            Text_.Font = Theme.Mono; Text_.WordWrap = false; Text_.DetectUrls = false; Text_.ScrollBars = RichTextBoxScrollBars.Both;
            Text_.HandleCreated += delegate { Theme.DarkScroll(Text_); };
            Empty = Theme.Label("No log yet: larp writes one when the game starts.", Theme.Body, Theme.Text);
            Controls.AddRange(new Control[] { Text_, Empty });
        }

        public int Flow(int width)
        {
            int h = Math.Max(Theme.S(200), Room == null ? Theme.S(400) : Room());
            Size = new Size(width, h);
            int pad = Theme.S(16);
            Text_.SetBounds(pad, pad, width - 2 * pad, h - 2 * pad);
            Empty.Location = new Point(Theme.S(26), Theme.S(24));
            return h;
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(14), Theme.Deep, Theme.Border);
        }
    }

    partial class MainForm
    {
        LogPanel logPanel;
        UnderTabs logFilter;
        FieldBox logSearch;
        CheckBox logFollow;
        string logShown;       // the log file shown
        long logLength = -1;   // its length when it was read
        string logFilterShown;
        readonly System.Windows.Forms.Timer logTimer = new System.Windows.Forms.Timer();
        bool logTimerSet;
        [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
        static extern IntPtr SendMessage(IntPtr window, int message, IntPtr wparam, string lparam);

        partial void PageConsole()
        {
            logFilter = new UnderTabs("All", "Warnings", "Errors");
            logFilter.AccessibleName = "Log lines shown";
            logFilter.Picked += delegate { ReadLog(true); };
            logSearch = new FieldBox(false);
            logSearch.Box.AccessibleName = "Search the log";
            logSearch.Box.TextChanged += delegate { ReadLog(true); };
            // "Search" in the empty box (Windows' cue banner, EM_SETCUEBANNER).
            logSearch.Box.HandleCreated += delegate { SendMessage(logSearch.Box.Handle, 0x1501, (IntPtr)1, "Search"); };
            logFollow = new CheckBox();
            logFollow.Text = "Follow"; logFollow.Font = Theme.Body; logFollow.ForeColor = Theme.Text; logFollow.BackColor = Theme.Base;
            logFollow.FlatStyle = FlatStyle.Flat; logFollow.FlatAppearance.BorderColor = Theme.Edge; logFollow.AutoSize = true;
            logFollow.Checked = store.Get("log_follow", "on") == "on";
            logFollow.CheckedChanged += delegate { store.Set("log_follow", logFollow.Checked ? "on" : "off"); if (logFollow.Checked) ReadLog(false); };
            // (1.4 test: the empty log's own Open logs folder is gone; the one under the log stays.)
            logPanel = new LogPanel();
            logPanel.Room = delegate { return content.ClientSize.Height - Px(260); };
            ButtonRow under = Buttons(Do("Open logs folder", OpenLogs, "Opens the folder of larp's logs in Explorer: one file a run, the last 8 kept. Send the newest with a bug report."),
                Do("Save a bug report", SaveBugReport, BugReport.Help));
            under.Same = false;
            AddTab("Console", "larp's newest log, as the game writes it.", false, null, delegate { logLength = -1; ReadLog(true); logTimer.Start(); },
                new FilterLine(logFilter, logSearch, logFollow), logPanel, under);
            logTimer.Interval = 1000;
            if (logTimerSet) return;
            logTimerSet = true;
            logTimer.Tick += delegate
            {
                if (tabs.Count == 0 || tabs[current].Name != "Console") { logTimer.Stop(); return; }
                if (logFollow.Checked) ReadLog(false);
            };
        }

        // The log to show: the run's own while it runs, else the newest larp-*.log (null: none).
        string NewestLog()
        {
            if (game != null && File.Exists(logPath)) return logPath;
            return NewestLogIn(Store.LogDir);
        }

        // The newest larp-*.log in `dir` (null: none).
        public static string NewestLogIn(string dir)
        {
            try
            {
                if (!Directory.Exists(dir)) return null;
                string[] logs = Directory.GetFiles(dir, "larp-*.log");
                if (logs.Length == 0) return null;
                Array.Sort(logs, StringComparer.Ordinal);
                return logs[logs.Length - 1];
            }
            catch (Exception) { return null; }
        }

        // Whether a line is shown with the filter `filter` and the search words `find`.
        public static bool LogLineShown(string line, string filter, string find)
        {
            if (filter == "Errors" && !(line.Contains("ERROR") || line.StartsWith("Error: ", StringComparison.Ordinal))) return false;
            if (filter == "Warnings" && !(line.Contains("WARN") || line.Contains("ERROR") || line.StartsWith("Error: ", StringComparison.Ordinal))) return false;
            return string.IsNullOrEmpty(find) || line.IndexOf(find, StringComparison.OrdinalIgnoreCase) >= 0;
        }

        // The log read again (when it grew, or `again`), filtered, its last 4000 lines shown; to its end with Follow.
        void ReadLog(bool again)
        {
            if (logPanel == null || logPanel.IsDisposed) return;
            string path = NewestLog();
            logPanel.Empty.Visible = path == null;
            logPanel.Text_.Visible = path != null;
            if (path == null) return;
            long length;
            try { length = new FileInfo(path).Length; } catch (Exception) { return; }
            string filter = logFilter.Current + "|" + logSearch.Box.Text;
            if (!again && path == logShown && length == logLength && filter == logFilterShown) return;
            logShown = path; logLength = length; logFilterShown = filter;
            List<string> lines = new List<string>();
            try
            {
                using (FileStream f = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader r = new StreamReader(f, Encoding.UTF8))
                {
                    string line;
                    while ((line = r.ReadLine()) != null)
                        if (LogLineShown(line, logFilter.Current, logSearch.Box.Text)) { lines.Add(line); if (lines.Count > 8000) lines.RemoveRange(0, 4000); }
                }
            }
            catch (Exception e) { lines.Add("The log could not be read: " + e.Message); }
            if (lines.Count > 4000) lines.RemoveRange(0, lines.Count - 4000);
            logPanel.Text_.Text = string.Join("\n", lines.ToArray());
            if (logFollow.Checked) { logPanel.Text_.SelectionStart = logPanel.Text_.TextLength; logPanel.Text_.ScrollToCaret(); }
        }
    }

    // The Console's line over the log: the filters, the search box and Follow.
    class FilterLine : Panel, IFlow
    {
        readonly UnderTabs tabs;
        readonly FieldBox search;
        readonly CheckBox follow;

        public FilterLine(UnderTabs tabs, FieldBox search, CheckBox follow)
        {
            BackColor = Color.Transparent;
            this.tabs = tabs; this.search = search; this.follow = follow;
            Controls.AddRange(new Control[] { tabs, search, follow });
        }

        public int Flow(int width)
        {
            int th = tabs.Flow(Math.Min(width / 2, tabs.Natural)), h = Math.Max(th, Flows.ButtonH);
            tabs.Location = new Point(0, (h - th) / 2);
            int fw = follow.PreferredSize.Width;
            int sw = Math.Max(Theme.S(120), Math.Min(Theme.S(220), width - tabs.Width - fw - Theme.S(48)));
            search.SetBounds(tabs.Width + Theme.S(24), (h - Flows.ButtonH) / 2, sw, Flows.ButtonH);
            follow.Location = new Point(search.Right + Theme.S(16), (h - follow.PreferredSize.Height) / 2);
            Size = new Size(width, h);
            return h;
        }
    }
}
