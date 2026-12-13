// The Play tab (1.4): the settings that matter most (the console, the size, the upscaler and its quality, frame
// generation, pacing and the frame rate cap), then whether everything is ready, a line with a coloured dot each (the
// game, the shaders, the NVIDIA shader heap, the System tab's checks, this version and updates, Developer mode, the
// one-time reset's note), every button one size, and this PC's card and its memory beside Save a bug report. After a
// run that ended in an error, its code, what it means and what to try come first. Play itself is in the footer every
// tab has (Shell.cs); "Update to X.Y" shows above it when a newer release is out.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    partial class MainForm
    {
        static readonly string[] PlayRows = { "console", "resolution", "upscaler", "upscaler_mode", "framegen", "pacing", "fps" };

        partial void PagePlay()
        {
            // ---- the last run's error ----
            CardStack error = new CardStack();
            Label errorHead = Theme.Label("The last run ended with an error", Theme.Strong, Theme.Bad);
            StatusLine errorCode = new StatusLine("Code", null), errorWhat = new StatusLine("What it means", null), errorTry = new StatusLine("What to try", null);
            foreach (StatusLine l in new StatusLine[] { errorCode, errorWhat, errorTry }) l.Value.ForeColor = Theme.Text;
            error.Add(errorHead, errorCode, errorWhat, errorTry, Buttons(Do("Save a bug report", SaveBugReport, BugReport.Help), Do("Show the log", delegate { ShowTab("Console"); }, "The run's log on the Console tab.")));

            // ---- the settings that matter most ----
            CardStack main = new CardStack();
            List<Opt> rows = new List<Opt>();
            foreach (string k in PlayRows) { Opt o = Array.Find(opts, x => x.Key == k); if (o != null) rows.Add(o); }
            OptionsPanel key = new OptionsPanel(store, help, Px(400), rows.ToArray(), Changed);
            key.HeightChanged += delegate { Relayout(); };
            panels.Add(key);
            main.Add(key);

            // ---- whether everything is ready ----
            DotCard ready = new DotCard();
            ready.Gap = 8;
            DotLine gameLine = new DotLine(Do("Pick the game…", PickGame, "Your own copy of the game: its game_scarlett_master.exe (or game.exe) in the folder that also holds shaders.rpf. No game files come with dilih-stable."));
            DotLine shaders = new DotLine(null);
            DotLine heap = new DotLine(Do("Set (admin)", ShaderHeap, "Puts a larger shader heap into larp's NVIDIA driver profile (at the driver's 512 MB the game can crash). Needs administrator rights once; Windows asks."));
            DotLine system = new DotLine(Do("Open System", delegate { ShowTab("System"); }, "The checks of this PC: what can make the game slow or crash, with one-click fixes."));
            Button versionButton = Do("Check for updates", delegate { if (newer != null) InstallUpdate(); else { CheckForUpdate(); Say("Asking GitHub for the newest release…"); } },
                "Asks the public repository's releases whether a newer dilih-stable is out (nothing about this PC is sent). Nothing is installed without your click.");
            DotLine version = new DotLine(versionButton);
            DotLine dev = new DotLine(Do("Turn off", delegate { DevMode(false); }, "Developer mode off: the settings locked for players are locked again."));
            DotLine reset = new DotLine(Do("OK", delegate { Defaults.CloseNote(store); Fill(); }, "Closes this note. The settings stay as they are now; change them on Settings whenever you like."));
            DotLine saveSet = new DotLine(Do("Saves", delegate { ShowTab("Saves"); }, "The Saves tab: your slots, which to play, save sets, backups."));
            DotLine pc = new DotLine(Do("Save a bug report", SaveBugReport, BugReport.Help));
            pc.Text_.Font = Theme.Small;
            pc.Text_.ForeColor = Theme.Dim;
            ready.Add(reset, gameLine, shaders, heap, system, version, saveSet, dev, pc);

            Stack body = AddTab("Play", "The settings that matter most, and whether everything is ready. Every setting is on Settings.", true, null, null, error, main, ready);

            refreshers.Add(delegate
            {
                string exe = store.Get("game_exe", "");
                gameLine.Text_.Text = "Game: " + (exe.Length == 0 ? "not picked yet" : !File.Exists(exe) ? "not found (" + exe + ")" : exe);
                gameLine.Dot = File.Exists(exe) ? Theme.Good : Theme.Bad;
                gameLine.Action.Visible = !File.Exists(exe);
                bool readyShaders = store.Get("shaders_ready", "") == Version;
                shaders.Text_.Text = "Shaders: " + (readyShaders ? "prepared for this version (Play checks what changed)" : "Play prepares them first (some minutes the first time)");
                shaders.Dot = readyShaders ? Theme.Good : Theme.Warn;
                bool nvidia = cardName != null && HeapCheck(cardName);
                string h = store.Get("heap", "");
                heap.Text_.Text = "NVIDIA shader heap: " + (HeapUnset(h) ? "not set (the game can crash)" : h == "set" ? "set" : "not checked yet (Play checks it)");
                heap.Dot = HeapUnset(h) ? Theme.Warn : h == "set" ? Theme.Good : Theme.Faint;
                heap.Action.Visible = HeapUnset(h);
                ready.Show(heap, nvidia);
                string sum = checks == null ? null : SystemChecks.Summary(checks);
                system.Text_.Text = "System: " + (sum == null ? "not checked yet" : sum);
                system.Dot = sum == null ? Theme.Faint : sum == "All good" ? Theme.Good : Theme.Warn;
                version.Text_.Text = newer != null ? "Version " + Updates.Current + ": " + newer.Version + " is out" : "Version " + Updates.Current;
                version.Dot = newer != null ? Theme.Warn : Theme.Faint;
                versionButton.Text = newer != null ? "Update to " + newer.Version : "Check for updates";
                saveSet.Text_.Text = "Save set: " + ActiveSet() + (ActiveSet() == Saves.DefaultSet ? "" : " (switch sets on the Saves tab)");
                saveSet.Dot = Theme.Faint;
                dev.Text_.Text = "Developer mode: on, every locked setting is unlocked (testing only)";
                dev.Dot = Theme.Bad;
                ready.Show(dev, Settings.Dev(store));
                string note = Defaults.Note(store);
                reset.Text_.Text = "Changed once for 1.4 (your other settings carried over): " + note.Replace("\n", "; ");
                reset.Dot = Theme.Accent;
                ready.Show(reset, note.Length > 0);
                pc.Text_.Text = "This PC: " + (cardName == null ? "no graphics card found" : string.Format("{0}, {1:0} GB", cardName, cardGb));
                body.Show(error, lastCode.HasValue && lastCode.Value != 0 && game == null);
                if (lastCode.HasValue)
                {
                    ExitCodes.Meaning m = ExitCodes.Explain(lastCode.Value, lastError);
                    errorCode.Value.Text = m.Code;
                    errorWhat.Value.Text = m.What;
                    errorTry.Value.Text = m.Try;
                }
            });
            // The System tab's checks are read once in the background, for the System line.
            if (checks == null && !checking) ReadChecks(true);
        }

        void OpenUrl(string url)
        {
            try { Process.Start(url); }
            catch (Exception e) { Say("The page could not be opened: " + e.Message, true); }
        }

        // ---- updates ----

        // On Check for updates (and once a start with Check for updates at start on: Updates.Wanted), in the background:
        // the public repository's latest release (GitHub's API, nothing of this PC sent). Newer than this one: "Update to
        // X.Y" above Play. Nothing is installed without the player's click.
        partial void CheckForUpdate()
        {
            ThreadPool.QueueUserWorkItem(delegate
            {
                Updates.Release r = null;
                string failed = null;
                try { r = Updates.Latest(); }
                catch (Exception e) { failed = e.Message; }   // offline, or GitHub said no
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        if (r != null && Updates.Newer(r.Version, Updates.Current)) { newer = r; Say("dilih-stable " + r.Version + " is out: Update to " + r.Version + " above Play."); }
                        else if (status.Text.StartsWith("Asking GitHub", StringComparison.Ordinal)) Say(failed != null ? "No answer from GitHub: " + failed : "This is the newest release.");
                        Fill();
                    });
                }
                catch (InvalidOperationException) { }
            });
        }

        void InstallUpdate()
        {
            if (newer == null) return;
            string larp = Settings.LarpExe();
            if (larp == null) { Say("larp.exe is not beside this launcher: nothing to update.", true); return; }
            if (game != null || CpuLevel.Running()) { Ask.Tell(this, "Update", "larp is running: close the game first."); return; }
            string root = Settings.Root(larp);
            if (!Ask.Show(this, new Question
            {
                Title = "Update to " + newer.Version,
                Does = "Downloads dilih-stable " + newer.Version + " and puts it in place of this version's files, then restarts the launcher.",
                Why = "A newer release is out (this is " + Updates.Current + "). The download is checked against the release's SHA256SUMS and refused if it does not match.",
                Changes = "This folder's program files → " + newer.Version + "\nKept: settings.ini, launcher.ini, saves and data\\, the shader cache, bin\\bindings.ini, bin\\mfg and bin\\vise",
                RestartLauncher = true,
                Undo = "the replaced files are kept in update\\before-" + Updates.Current + "\\",
                Details = newer.ZipUrl + "\n" + (newer.SumsUrl ?? "(no SHA256SUMS: the update will be refused)"),
                Go = "Update to " + newer.Version, Stay = "Not now"
            })) return;
            Busy(true);
            Say("Downloading dilih-stable " + newer.Version + "…");
            Updates.Release r = newer;
            ThreadPool.QueueUserWorkItem(delegate
            {
                string failed = null, restart = null;
                try { restart = Updates.Install(r, root, Application.ExecutablePath, delegate(string step) { try { BeginInvoke((MethodInvoker)delegate { Say(step); }); } catch (InvalidOperationException) { } }); }
                catch (Exception e) { failed = e.Message; }
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        Busy(false);
                        if (failed != null) { Say("The update was not installed: " + failed, true); Ask.Tell(this, "Update", "The update was not installed: " + failed + "\n\nNothing of this version was changed."); return; }
                        SaveStore();
                        try { Process.Start(new ProcessStartInfo(restart, "--updated " + Updates.Current) { WorkingDirectory = Path.GetDirectoryName(restart) }); }
                        catch (Exception e) { Ask.Tell(this, "Update", "dilih-stable " + r.Version + " is installed. Start the launcher again (" + e.Message + ")."); }
                        Application.Exit();
                    });
                }
                catch (InvalidOperationException) { }
            });
        }
    }
}
