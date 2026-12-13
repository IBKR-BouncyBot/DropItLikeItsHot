// The VISE page (1.4 test, owner 12-12): reached from the Add-ons tab's VISE card (Manage VISE), not a tab of the sidebar
// (it belongs to Add-ons, which stays lit while it is shown; a seventh tab for one add-on would crowd the sidebar, and
// it has nothing to show until VISE is installed). Rows as on the Settings pages: each plugin and script with its name,
// one plain line about it and an On/Off switch (ViseParts: off is VISE's own .disabled\ folder beside it, nothing is
// deleted); the scripts' count against VISE's max_scripts; the player's own files marked; the opt-in autosave script
// (Autosave.cs); the examples left to VISE's in-game menu; Open folder.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

namespace Larp
{
    // One of VISE's parts as a row: its name (and "your own"), a line about it, and On/Off at the right.
    class PartLine : Panel, IFlow
    {
        public readonly ViseParts.Part Part;
        readonly Label name, own, about;
        public readonly Segmented Switch;
        bool setting;
        public event Action<PartLine, bool> Flipped;   // the switch moved by the player: on or off

        public PartLine(ViseParts.Part part)
        {
            Part = part;
            BackColor = Theme.Surface;
            name = Theme.Label(part.Name, Theme.Body, Theme.Text);
            own = Theme.Label("your own", Theme.Figures, Theme.Faint);
            own.Visible = part.Own;
            about = Theme.Label(part.About, Theme.Small, Theme.Dim);
            Opt row = new Opt(Group.Addons, "vise_part", part.Name, "off", new string[] { "on", "off" }, new string[] { "On", "Off" }, part.About) { Kind = Kind.Segments };
            Switch = new Segmented(row);
            Switch.AccessibleName = part.Name;
            Switch.AccessibleDescription = part.About;
            Set(part.On);
            Switch.PickedChanged += delegate { if (!setting && Flipped != null) Flipped(this, Switch.Picked == 0); };
            Controls.AddRange(new Control[] { name, own, about, Switch });
        }

        // The switch shown at `on`, without telling anyone.
        public void Set(bool on)
        {
            setting = true;
            try { Switch.Picked = on ? 0 : 1; }
            finally { setting = false; }
        }

        public int Flow(int width)
        {
            int sw = Math.Min(Theme.S(160), width / 3), gap = Theme.S(16), left = Math.Max(Theme.S(80), width - sw - gap);
            name.Location = new Point(0, 0);
            own.Location = new Point(name.PreferredWidth + Theme.S(8), (name.PreferredHeight - own.PreferredHeight) / 2 + 1);
            about.MaximumSize = new Size(left, 0);
            about.Location = new Point(0, name.PreferredHeight + Theme.S(2));
            int textH = about.Bottom, h = Math.Max(textH, OptionsPanel.H);
            Switch.SetBounds(width - sw, (h - OptionsPanel.H) / 2, sw, OptionsPanel.H);
            Size = new Size(width, h);
            return h;
        }
    }

    partial class MainForm
    {
        void PageVise()
        {
            Button back = Do("← Add-ons", delegate { ShowTab("Add-ons"); }, "Back to the Add-ons tab.", ButtonKind.Ghost);
            ButtonRow backRow = Buttons(back);
            backRow.Same = false;
            Label state = Theme.Label("", Theme.Body, Theme.Text);
            // The autosave is in but would not run (1.4 review): VISE off, or its Luau plugin off.
            Label autosaveOff = Theme.Label("", Theme.Body, Theme.Warn);

            CardStack plugins = new CardStack();
            plugins.Gap = 10;
            Stack pluginRows = new Stack(Theme.Surface);
            pluginRows.Gap = 12;
            plugins.Add(Theme.Label("Plugins", Theme.Strong, Theme.Text),
                Theme.Label("VISE's parts in plugins\\. Off: moved into plugins\\.disabled\\, VISE's own place for it; nothing is deleted. Taken at the next start.", Theme.Small, Theme.Dim),
                pluginRows);

            CardStack scripts = new CardStack();
            scripts.Gap = 10;
            Label scriptsNote = Theme.Label("", Theme.Small, Theme.Dim);
            Stack scriptRows = new Stack(Theme.Surface);
            scriptRows.Gap = 12;
            Button installAutosave = Do("Install autosave", InstallAutosave,
                "Copies dilih-stable's autosave script from bin\\vise-scripts\\ into bin\\vise\\scripts\\ and turns it on. Nothing else installs it: not an update, not VISE's Install or Update.");
            Button openVise = Do("Open folder", delegate { string l = Settings.LarpExe(); if (l != null) OpenFolder(Path.Combine(Path.GetDirectoryName(l), "vise")); },
                "VISE's folder (bin\\vise\\) in Explorer: plugins\\, scripts\\ and mods\\ for files of your own.", ButtonKind.Ghost);
            ButtonRow scriptButtons = Buttons(installAutosave, openVise);
            scriptButtons.Same = false; scriptButtons.Min = 110;
            scripts.Add(Theme.Label("Scripts", Theme.Strong, Theme.Text), scriptsNote, scriptRows, scriptButtons);

            Stack viseBody = AddTab("VISE", "letilav0/VISE (MIT), someone else's script extender and mod loader: each plugin and script on or off. F4 or Insert opens its menu in the game.", false, null, null,
                backRow, state, autosaveOff, plugins, scripts);
            Tab page = tabs[tabs.Count - 1];
            page.Under = "Add-ons";
            page.Nav.Visible = false;

            string shownKey = null;
            refreshers.Add(delegate
            {
                string larp = Settings.LarpExe(), v = Vise.Installed(larp);
                string dir = larp == null ? null : Path.Combine(Path.GetDirectoryName(larp), "vise");
                bool there = v != null && dir != null;
                bool on = Settings.Value(store, opts, "vise") == "on";
                state.Text = !there ? "VISE is not installed: Add-ons > VISE > Install downloads it." : "VISE " + (v.Length == 0 ? "(installed by hand)" : v) + (on ? ", loaded with the game." : ", off: Load with the game on the Add-ons tab turns it on.");
                plugins.Visible = scripts.Visible = there;
                if (!there) { shownKey = null; viseBody.Show(autosaveOff, false); return; }
                ViseParts.Migrate(dir);
                // The first time VISE is managed here (1.4.0 put its plugins straight into plugins\): every plugin starts
                // off, the player turns on each (owner 12-12). A VISE installed since puts new plugins into .disabled\.
                if (store.Get(ViseParts.FirstOnKey, "").Length == 0)
                {
                    List<string> off = ViseParts.AllPluginsOff(dir);
                    store.Set(ViseParts.FirstOnKey, "off");
                    SaveStore();
                    if (off.Count > 0) Store.Note("VISE: its plugins start off (" + string.Join(", ", off.ToArray()) + "); turn on each on the VISE page");
                }
                List<ViseParts.Part> list = ViseParts.List(dir);
                string idle = AutosaveIdle(list, on);
                autosaveOff.Text = idle ?? "";
                viseBody.Show(autosaveOff, idle != null);
                int running = list.FindAll(x => !x.Plugin && x.On).Count, max = ViseParts.MaxScripts(dir);
                scriptsNote.Text = "Scripts in scripts\\: " + running + " of " + max + " on (VISE runs at most " + max + ", max_scripts in vise.ini). Off: moved into scripts\\.disabled\\. "
                    + "Example scripts: VISE's menu in game (F4 or Insert) > Luau Scripts.";
                scriptButtons.Show(installAutosave, larp != null && !Autosave.Present(larp) && File.Exists(Autosave.Optional(larp)));
                string key = string.Join("|", list.ConvertAll(x => x.Rel + (x.On ? "+" : "-")).ToArray());
                if (key != shownKey)
                {
                    shownKey = key;
                    Fill(pluginRows, list.FindAll(x => x.Plugin), dir, "No plugins in plugins\\.");
                    Fill(scriptRows, list.FindAll(x => !x.Plugin), dir, "No scripts in scripts\\. Install autosave, or VISE's menu in game installs its examples.");
                }
                foreach (Stack rows in new Stack[] { pluginRows, scriptRows })
                    foreach (Control c in rows.Controls) { PartLine l = c as PartLine; if (l != null) l.Switch.Enabled = !busy; }
            });
        }

        // `rows` made again with a line for each of `parts`, or `none` when there is no part.
        void Fill(Stack rows, List<ViseParts.Part> parts, string dir, string none)
        {
            Control[] old = new Control[rows.Controls.Count];
            rows.Controls.CopyTo(old, 0);
            rows.Controls.Clear();
            foreach (Control c in old) c.Dispose();
            foreach (ViseParts.Part p in parts)
            {
                PartLine line = new PartLine(p);
                line.Flipped += delegate(PartLine l, bool on) { if (!FlipPart(dir, l.Part, on)) l.Set(l.Part.On); };
                rows.Add(line);
            }
            if (parts.Count == 0) rows.Add(Theme.Label(none, Theme.Small, Theme.Dim));
            Relayout();
        }

        // Part `p` turned on or off (ViseParts.Set); false when it was not (larp running, the player said no, VISE's limit).
        bool FlipPart(string dir, ViseParts.Part p, bool on)
        {
            if (on == p.On) return true;
            if (CpuLevel.Running()) { Ask.Tell(this, "VISE", "larp is running: close it first (VISE picks up a change at the next start)."); return false; }
            if (on && p.Name.Equals("vise-mnk.asi", StringComparison.OrdinalIgnoreCase)
                && !Ask.Show(this, new Question { Title = "VISE keyboard and mouse", Does = "Turns on VISE's own keyboard and mouse plugin.",
                    Why = "It fights larp's keyboard and mouse: both drive the game at once. Turn larp's off (Settings > Controls) if you use VISE's.",
                    Undo = "Turn it off again here.", Go = "Turn on", Stay = "Cancel", Warning = true })) return false;
            string why = ViseParts.Set(dir, p, on);
            if (why != null) { Ask.Tell(this, "VISE", p.Name + " was not changed: " + why); return false; }
            Store.Note("VISE: " + p.Name + (p.On ? " turned on" : " turned off"));
            BeginInvoke((MethodInvoker)Fill);   // after the switch's own event: Fill makes its line again
            return true;
        }

        // Why the autosave script that is in and on does not run (null: it runs, or it is not in): VISE off, or vise-luau.asi
        // (the plugin that runs scripts) off or missing.
        public static string AutosaveIdle(List<ViseParts.Part> parts, bool viseOn)
        {
            ViseParts.Part autosave = parts.Find(x => !x.Plugin && x.On && x.Name.Equals(Autosave.Name, StringComparison.OrdinalIgnoreCase));
            if (autosave == null) return null;
            ViseParts.Part luau = parts.Find(x => x.Plugin && x.Name.Equals(ViseParts.Luau, StringComparison.OrdinalIgnoreCase));
            if (!viseOn) return "The autosave script is on but does not run: VISE is off (Add-ons > VISE > Load with the game).";
            if (luau == null || !luau.On) return "The autosave script is on but does not run: " + ViseParts.Luau + " is " + (luau == null ? "not in plugins\\" : "off") + " (it runs VISE's scripts; Plugins, below).";
            return null;
        }

        // dilih-stable's autosave script put in from the package (Autosave) and turned on, within VISE's script limit.
        void InstallAutosave()
        {
            string larp = Settings.LarpExe();
            if (larp == null) return;
            if (CpuLevel.Running()) { Ask.Tell(this, "Autosave", "larp is running: close it first."); return; }
            string dir = Path.Combine(Path.GetDirectoryName(larp), "vise");
            try
            {
                Autosave.Install(larp);
                ViseParts.Part p = ViseParts.List(dir).Find(x => !x.Plugin && x.Name.Equals(Autosave.Name, StringComparison.OrdinalIgnoreCase));
                string why = p == null ? "not found after copying" : ViseParts.Set(dir, p, true);
                Store.Note("autosave script installed" + (why == null ? " and on" : ", left off: " + why));
                if (why != null) Ask.Tell(this, "Autosave", "Installed, but left off: " + why);
                else Say("Autosave script installed and on (it runs while VISE and vise-luau.asi are on).");
                // The script runs only with VISE's Luau plugin on: offered, asked first (1.4 review).
                ViseParts.Part luau = ViseParts.List(dir).Find(x => x.Plugin && x.Name.Equals(ViseParts.Luau, StringComparison.OrdinalIgnoreCase));
                if (why == null && luau != null && !luau.On && Ask.Show(this, new Question { Title = "Autosave", Does = "Turns on " + ViseParts.Luau + ", VISE's plugin that runs Luau scripts.",
                        Why = "The autosave script runs only while it is on.", Changes = "bin\\vise\\plugins\\.disabled\\" + ViseParts.Luau + " → bin\\vise\\plugins\\",
                        Undo = "Turn it off again on this page.", Go = "Turn on", Stay = "Not now" }))
                {
                    string not = ViseParts.Set(dir, luau, true);
                    Store.Note("VISE: " + ViseParts.Luau + (not == null ? " turned on for the autosave" : " not turned on: " + not));
                    if (not != null) Ask.Tell(this, "Autosave", ViseParts.Luau + " was not turned on: " + not);
                }
            }
            catch (Exception e) { Say("The autosave script could not be installed: " + e.Message, true); }
            Fill();
        }
    }
}
