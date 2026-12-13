// Pictures of the launcher's views for a look at the layout (`dilih-stable.exe --shots <folder>`): the 22 views of the
// reference design (every tab, the Settings pages, the key editor, three dialogs, four tabs maximised), drawn off-screen
// into PNGs at the scaling the test variables give (LARP_LAUNCHER_TEST_DPI, LARP_LAUNCHER_TEST_TEXT). The window is
// placed far off the screens and never activated; no question is asked, nothing is started or downloaded. Run it with
// LARP_LAUNCHER_DIR pointing at a scratch folder and from a scratch package folder (scripts\launcher-shots.ps1 does).
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;

namespace Larp
{
    static class Shots
    {
        [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);

        // The views, by their file names (the reference's).
        public static readonly string[] Views = {
            "01-play", "02-system", "03-settings-graphics", "04-settings-upscaling-framegen", "05-settings-controls-keyboard",
            "06-settings-controls-controller", "07-settings-game-folders", "08-settings-advanced", "09-addons", "10-saves", "11-console",
            "12-keys-editor-on-foot", "13-dialog-graphics-for-larp", "14-dialog-apply-all", "15-dialog-remove-vise",
            "16-wide-settings-maximised", "17-wide-play-maximised", "18-wide-addons-maximised", "19-wide-saves-maximised",
            "20-play-150-text125", "21-settings-150-text125", "22-dialog-150-text125" };

        // A window as it looks, frame and all, into `file`.
        public static void Save(Form f, string file)
        {
            Application.DoEvents();
            using (Bitmap b = new Bitmap(f.Width, f.Height))
            {
                using (Graphics g = Graphics.FromImage(b))
                {
                    IntPtr dc = g.GetHdc();
                    bool ok = PrintWindow(f.Handle, dc, 0);
                    g.ReleaseHdc(dc);
                    if (!ok) f.DrawToBitmap(b, new Rectangle(0, 0, f.Width, f.Height));
                }
                b.Save(file, ImageFormat.Png);
            }
        }

        static void Place(Form f, int w, int h)
        {
            f.StartPosition = FormStartPosition.Manual;
            f.ShowInTaskbar = false;
            f.Location = new Point(-32000 + 200, -32000 + 200);
            f.Size = new Size(w, h);
        }

        public static int Take(string dir)
        {
            Directory.CreateDirectory(dir);
            MainForm.Quiet = true;
            Ask.Answer = delegate { return false; };
            using (MainForm f = new MainForm())
            {
                Place(f, Theme.S(936), Theme.S(800));
                f.Show();
                Application.DoEvents();
                Place(f, Theme.S(936), Theme.S(800));
                foreach (string view in Views)
                {
                    bool wide = view.StartsWith("1", StringComparison.Ordinal) && view.Contains("wide");
                    if (wide) Place(f, 2576, 1408); else Place(f, Theme.S(936), Theme.S(800));
                    try { f.Shot(view, Path.Combine(dir, view + ".png")); }
                    catch (Exception e) { File.WriteAllText(Path.Combine(dir, view + ".error.txt"), e.ToString()); }
                }
                f.Close();
            }
            return 0;
        }
    }

    partial class MainForm
    {
        // View `view` set up and saved into `file`.
        internal void Shot(string view, string file)
        {
            Relayout();
            Application.DoEvents();
            Action<string> page = delegate(string name) { ShowTab("Settings"); ShowSettings(name); };
            Action<string> explain = delegate(string key) { Opt o = Array.Find(opts, x => x.Key == key); if (o != null) help.Row(o, store); Relayout(); };
            string tab = view.Substring(3);
            if (tab.StartsWith("play") || tab.StartsWith("wide-play")) { ShowTab("Play"); explain("upscaler_mode"); }
            else if (tab.StartsWith("system")) { ShowTab("System"); lastFacts = SystemChecks.Read(store, Settings.LarpExe(), null, true); checks = SystemChecks.Judge(lastFacts); checking = false; shownChecks = null; Fill(); }
            else if (tab.StartsWith("settings-graphics")) { page("Graphics"); explain("resolution"); }
            else if (tab.StartsWith("settings-upscaling") || tab.StartsWith("wide-settings")) { page("Upscaling & Frame generation"); explain("fps"); }
            else if (tab.StartsWith("settings-controls-keyboard")) { store.Set("controls", "kbm"); ModeShown(); page("Controls"); explain("mnk"); }
            else if (tab.StartsWith("settings-controls-controller")) { store.Set("controls", Settings.PadMode); ModeShown(); page("Controls"); explain("pad_rumble"); store.Set("controls", "kbm"); }
            else if (tab.StartsWith("settings-game")) { page("Game & Folders"); explain("console"); }
            else if (tab.StartsWith("settings-advanced")) { page("Advanced"); explain("precompile"); }
            else if (tab.StartsWith("settings-150")) { page("Upscaling & Frame generation"); explain("fps"); }
            else if (tab.StartsWith("addons") || tab.StartsWith("wide-addons")) ShowTab("Add-ons");
            else if (tab.StartsWith("saves") || tab.StartsWith("wide-saves")) ShowTab("Saves");
            else if (tab.StartsWith("console")) ShowTab("Console");
            else if (tab.StartsWith("keys")) { Preview(file, delegate { KeyBindings.Edit(this, BindingsIni()); }, true); return; }
            else if (tab.StartsWith("dialog"))
            {
                Preview(file, delegate
                {
                    if (tab.Contains("apply-all"))
                        Ask.Show(this, new Question { Title = "Apply all recommended", Does = "Makes these 3 changes to Windows settings.", Why = "Each is a check on this tab that can make the game slow or crash.",
                            Changes = "Hardware-accelerated GPU scheduling → On\nWindows graphics preference for larp.exe → High performance\nPage file size → Managed by Windows",
                            Admin = true, Restart = true, Undo = "each in Windows Settings, as on its own row", Go = "Apply 3 changes", Stay = "Cancel", Details = "HwSchMode = 2; GpuPreference=2; AutomaticManagedPagefile = true" });
                    else if (tab.Contains("remove-vise"))
                        Ask.Show(this, new Question { Title = "Remove VISE", Does = "Deletes VISE's files and turns it off.", Why = "Your own files (settings, scripts, mods) stay.",
                            Changes = "14 files deleted\nVISE → Off", Undo = "Install it again on this tab", Go = "Remove", Stay = "Cancel", Details = "bin\\vise\\ (VISE-files.txt lists them)" });
                    else
                        Ask.Show(this, new Question { Title = "Graphics for larp", Does = "Windows runs larp.exe on your graphics card, not the graphics built into the processor.",
                            Why = "On a PC with two graphics, Windows may pick the slower one for the game.", Changes = "Windows graphics preference for larp.exe → High performance",
                            Undo = "Settings > System > Display > Graphics", Go = "Set high performance", Stay = "Cancel",
                            Details = @"HKEY_CURRENT_USER\Software\Microsoft\DirectX\UserGpuPreferences" + "\n" + "<package>\\bin\\larp.exe = GpuPreference=2;" });
                }, false);
                return;
            }
            Relayout();
            Application.DoEvents();
            Relayout();
            Shots.Save(this, file);
        }

        // A dialog of `make` saved instead of shown.
        void Preview(string file, Action make, bool editor)
        {
            Action<Form> take = delegate(Form d)
            {
                d.StartPosition = FormStartPosition.Manual;
                d.ShowInTaskbar = false;
                d.Location = new Point(-31000, -31000);
                if (editor) d.Size = new Size(Theme.S(920), Theme.S(640));
                d.Show();
                Application.DoEvents();
                d.Location = new Point(-31000, -31000);
                Shots.Save(d, file);
                d.Hide();
            };
            Ask.Preview = take;
            KeyBindings.Preview = take;
            try { make(); }
            finally { Ask.Preview = null; KeyBindings.Preview = null; }
        }
    }
}
