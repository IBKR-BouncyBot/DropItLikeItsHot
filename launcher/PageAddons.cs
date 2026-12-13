// The Add-ons tab (1.4): a card each for the MFG Unlocker and VISE (someone else's mods, MIT), with the version there,
// Install/Update, Verify and Remove. VISE is not in the package (owner 12-12): Install downloads the newest release when
// pressed (Vise.Get). Its card is short: Install, Load with the game, Manage VISE (its own page, PageVise.cs: its
// plugins and scripts and the opt-in autosave script). Side by side on a wide window.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

namespace Larp
{
    // A line at the left and a part at the right, on one line (VISE: "Not installed." and Load with the game).
    class SideBySide : Panel, IFlow
    {
        readonly Control left, right;

        public SideBySide(Control left, Control right)
        {
            BackColor = Color.Transparent;
            this.left = left; this.right = right;
            Controls.Add(left); Controls.Add(right);
        }

        public int Flow(int width)
        {
            int rw = Math.Min(width * 3 / 5, Theme.S(320));
            int rh = Flows.Place(right, width - rw, 0, rw);
            int lh = Flows.Place(left, 0, 0, width - rw - Theme.S(12));
            left.Top = Math.Max(0, (rh - lh) / 2);
            Size = new Size(width, Math.Max(rh, lh));
            return Height;
        }
    }

    partial class MainForm
    {
        partial void PageAddons()
        {
            // ---- MFG Unlocker ----
            CardStack mfg = new CardStack();
            mfg.Gap = 10;
            Label mfgHas = Theme.Label("", Theme.Body, Theme.Text);
            Button mfgGet = null;
            mfgGet = Do("Install", delegate { MfgUnlocker.Get(this, mfgGet, delegate(string got) { store.Set("mfg_unlocker", "on"); SaveStore(); Push(); Fill(); }); },
                "Downloads the latest MFG Unlocker (github.com/dashdogy/MFG-Unlocker), checks it against the release's checksums, installs it as bin\\mfg\\winmm.dll and turns it on. Press it again to update.");
            Button mfgVerify = Do("Verify", delegate { VerifyAddon("MFG Unlocker", Path.Combine(Bin(), Addons.MfgRecord), Bin()); }, "Checks the installed files against what Install put there (their SHA-256).", ButtonKind.Ghost);
            Button mfgRemove = Do("Remove", RemoveMfg, "Deletes the MFG Unlocker files Install put there, after asking, and turns it off.", ButtonKind.Ghost);
            ButtonRow mfgButtons = Buttons(mfgGet, mfgVerify, mfgRemove);
            mfgButtons.Same = false; mfgButtons.Min = 110;
            Flows.Widths[mfgGet] = Px(170);
            mfg.Add(Theme.Label("MFG Unlocker", Theme.Strong, Theme.Text),
                Theme.Label("dashdogy/MFG-Unlocker (MIT): DLSS frame generation where NVIDIA does not offer it (2x on RTX 20/30, 3x and 4x on RTX 40). Installed as bin\\mfg\\winmm.dll. On or off: Settings > Upscaling & Frame generation.", Theme.Small, Theme.Dim),
                mfgHas, mfgButtons);

            // ---- VISE: install, on or off, and Manage VISE (its own page, PageVise) ----
            CardStack vise = new CardStack();
            vise.Gap = 10;
            Label viseHas = Theme.Label("", Theme.Body, Theme.Text);
            Button viseGet = null;
            viseGet = Do("Install", delegate { Vise.Get(this, viseGet, delegate(string got) { store.Set("vise", "on"); SaveStore(); Push(); Fill(); }); },
                "Downloads the newest VISE (github.com/letilav0/VISE) when you press it, checks it against the release's checksums and puts it in bin\\vise\\; Update does the same for a newer one: your vise.ini, scripts and mods are kept. Nothing is downloaded otherwise.");
            Button viseVerify = Do("Verify", delegate { VerifyAddon("VISE", Path.Combine(Path.Combine(Bin(), "vise"), Addons.ViseRecord), Path.Combine(Bin(), "vise")); }, "Checks the installed files against what Install put there (their SHA-256).", ButtonKind.Ghost);
            Button viseRemove = Do("Remove", RemoveVise, "Deletes VISE's files Install put there, after asking, and turns it off. Your vise.ini, scripts and mods stay.", ButtonKind.Ghost);
            Button viseManage = Do("Manage VISE →", delegate { ShowTab("VISE"); }, "VISE's plugins and scripts, each on or off, and the autosave script.");
            ButtonRow viseButtons = Buttons(viseGet, viseManage, viseVerify, viseRemove);
            viseButtons.Same = false; viseButtons.Min = 110;
            // The VISE mods row as "Load with the game", the same setting (its key in the store).
            Opt row = Array.Find(opts, o => o.Key == "vise");
            Opt load = new Opt(Group.Addons, row.Key, "Load with the game", row.Otherwise, row.Values, row.Names, row.Hint) { Env = row.Env, Sets = row.Sets, Kind = Kind.Segments };
            load.Names = new string[] { "On", "Off" };
            // Dimmed with its reason until VISE is in bin\vise\ (1.4 review: it looked active with nothing to load).
            load.Idle = ViseMissing;
            OptionsPanel viseRow = new OptionsPanel(store, help, Px(300), new Opt[] { load }, Changed);
            panels.Add(viseRow);
            vise.Add(Theme.Label("VISE", Theme.Strong, Theme.Text),
                Theme.Label("letilav0/VISE (MIT): a script extender and mod loader. Not included: Install downloads it. F4 or Insert opens its menu in the game.", Theme.Small, Theme.Dim),
                new SideBySide(viseHas, viseRow), viseButtons);

            Columns both = new Columns();
            both.Controls.Add(mfg);
            both.Controls.Add(vise);
            AddTab("Add-ons", "Mods by other people that larp can load, downloaded only when you ask and checked against their checksums.", false,
                delegate { int n = (MfgUnlocker.InstalledVersion(Settings.LarpExe()) != null ? 1 : 0) + (Vise.Installed(Settings.LarpExe()) != null ? 1 : 0); return n == 0 ? "" : n + " in"; },
                null, both);

            refreshers.Add(delegate
            {
                string larp = Settings.LarpExe();
                string m = MfgUnlocker.InstalledVersion(larp), v = Vise.Installed(larp);
                mfgHas.Text = m == null ? "Not installed." : "Installed: " + (m.Length == 0 ? "by hand (version not known)" : m) + (store.Get("mfg_unlocker", "off") == "on" ? ", on." : ", off.");
                viseHas.Text = v == null ? "Not installed." : v.Length == 0 ? "Installed by hand (version not known)." : "Installed: " + v + ".";
                mfgGet.Text = m == null ? "Install" : "Update";
                viseGet.Text = v == null ? "Install" : "Update";
                mfgVerify.Enabled = mfgRemove.Enabled = m != null && !busy;
                viseVerify.Enabled = viseRemove.Enabled = v != null && !busy;
                viseButtons.Show(viseManage, v != null);
                viseButtons.Show(viseVerify, v != null);
                viseButtons.Show(viseRemove, v != null);
            });
        }

        // Why Load with the game does nothing now: VISE is not in bin\vise\ (null: it is).
        public static string ViseMissing(Store s) { return Vise.Installed(Settings.LarpExe()) != null ? null : "VISE is not installed: Install downloads it into bin\\vise\\."; }

        string Bin() { string larp = Settings.LarpExe(); return larp == null ? Path.GetDirectoryName(Application.ExecutablePath) : Path.GetDirectoryName(larp); }

        void VerifyAddon(string name, string record, string dir)
        {
            int count;
            string bad = Addons.Verify(record, dir, out count);
            if (bad == null) Ask.Tell(this, name, "There is no record of what was installed (installed by hand, or before 1.4). Install/Update makes one.");
            else if (bad.Length == 0) Ask.Tell(this, name, "All " + count + " file" + (count == 1 ? "" : "s") + " match what was installed.");
            else Ask.Tell(this, name, "Changed or missing since it was installed: " + bad + ".\n\nUpdate puts them back.");
        }

        void RemoveMfg()
        {
            string larp = Settings.LarpExe();
            if (larp == null || MfgUnlocker.InstalledVersion(larp) == null) { Say("The MFG Unlocker is not installed."); return; }
            if (CpuLevel.Running()) { Ask.Tell(this, "MFG Unlocker", "larp is running: close it first."); return; }
            if (!Ask.Show(this, new Question { Title = "Remove MFG Unlocker", Does = "Deletes the MFG Unlocker's files that Install put there and turns it off.",
                Changes = "bin\\mfg\\winmm.dll (or the winmm.dll beside larp.exe it updated) and its version file. A file changed since is left.",
                Undo = "Install it again.", Go = "Remove", Stay = "Cancel", Warning = true })) return;
            try
            {
                List<string> left = MfgUnlocker.Remove(larp);
                store.Set("mfg_unlocker", "off");
                SaveStore(); Push(); Fill();
                if (left == null) Ask.Tell(this, "MFG Unlocker", "It was installed by hand: nothing was deleted (no record of what Install put there). It is turned off; delete its winmm.dll yourself to remove it.");
                else Say(left.Count == 0 ? "MFG Unlocker removed." : "MFG Unlocker removed; left because they were changed: " + string.Join(", ", left.ToArray()) + ".");
            }
            catch (Exception e) { Say("The MFG Unlocker could not be removed: " + e.Message, true); }
        }

        void RemoveVise()
        {
            string larp = Settings.LarpExe();
            if (larp == null || Vise.Installed(larp) == null) { Say("VISE is not installed."); return; }
            if (CpuLevel.Running()) { Ask.Tell(this, "VISE", "larp is running: close it first."); return; }
            if (!Ask.Show(this, new Question { Title = "Remove VISE", Does = "Deletes VISE's files that Install put in bin\\vise\\ and turns it off.",
                Changes = "VISE's program files and plugins. Your vise.ini, scripts\\ and mods\\ stay, and so does a file changed since.",
                Undo = "Install it again.", Go = "Remove", Stay = "Cancel", Warning = true })) return;
            try
            {
                List<string> left = Vise.Remove(larp);
                store.Set("vise", "off");
                SaveStore(); Push(); Fill();
                if (left == null) Ask.Tell(this, "VISE", "It was installed by hand: nothing was deleted (no record of what Install put there). It is turned off.");
                else Say(left.Count == 0 ? "VISE removed (your vise.ini, scripts and mods stay)." : "VISE removed; left because they were changed: " + string.Join(", ", left.ToArray()) + ".");
            }
            catch (Exception e) { Say("VISE could not be removed: " + e.Message, true); }
        }
    }
}
