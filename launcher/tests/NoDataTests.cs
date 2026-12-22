// The package has no data\ folder (#427: a tool that replaced an install's data\ with the package's took the saves):
// the first start makes data\7952987A\settings.ini from the defaults and an empty saves folder, never over what is
// there; and the saves are copied out of the install before Update & Restart and once a day, the last few kept.
using System;
using System.Collections.Generic;
using System.IO;

namespace Larp
{
    static partial class LauncherTests
    {
        static void NoDataTests()
        {
            string root = Temp("nodata"), data = Path.Combine(root, "data"), title = Path.Combine(data, Settings.TitleId);
            string ini = Path.Combine(title, "settings.ini"), saves = Path.Combine(title, "saves"), backups = Path.Combine(root, "backups");
            try
            {
                // A fresh install: no data\ at all (the install's own data folder: from and to are the same).
                Seed.Result r = Seed.Data(data, data, Seed.BuiltInIni());
                Same("no data: the first start makes settings.ini from the defaults", r.BuiltIn + " " + (r.Error == null) + " " + (File.ReadAllText(ini) == Seed.BuiltInIni()) + " " + Seed.FromBefore(ini), "True True True False");
                Same("no data: the saves folder is made, empty", Directory.Exists(saves) + " " + Directory.GetFileSystemEntries(saves).Length, "True 0");
                Same("no data: nothing to back up yet", "" + (Saves.AutoBackUp(saves, backups, DateTime.Now, "daily", 3) == null), "True");

                // The player's settings and saves: every later start leaves them as they are.
                File.WriteAllText(ini, "upscaler = fsr\r\n");
                MakeSave(saves, "SARC0000", "Company Cars", "first", 1);
                string before = Snapshot(data);
                r = Seed.Data(data, data, Seed.BuiltInIni());
                Same("no data: existing settings and saves untouched", r.BuiltIn + " " + r.Files + " " + (Snapshot(data) == before), "False 0 True");

                // Before an update: the saves and settings.ini copied out, the saves here unchanged.
                DateTime day = new DateTime(2026, 12, 1, 9, 0, 0);
                string made = Saves.AutoBackUp(saves, backups, day, "before-update", 3);
                Same("no data: backup before an update", Path.GetFileName(made) + " " + (Snapshot(made) == Snapshot(saves)) + " " + File.ReadAllText(made + ".settings.ini").Trim() + " " + (Snapshot(data) == before),
                    "saves-20261201-090000-before-update True upscaler = fsr True");
                // Once a day at Play: the second Play of a day makes none.
                string daily = Saves.AutoBackUp(saves, backups, day.AddHours(1), "daily", 3);
                Same("no data: one daily backup a day", Path.GetFileName(daily) + " " + (Saves.AutoBackUp(saves, backups, day.AddHours(2), "daily", 3) == null), "saves-20261201-100000-daily True");
                // Only the newest 3 automatic ones stay; one made by hand (Back up all) and one before a change never go.
                string hand = Saves.BackUp(saves, backups, day.AddMinutes(1), null), change = Saves.BackUpFirst(saves, backups, day.AddMinutes(2), "import");
                for (int i = 1; i <= 3; i++) Saves.AutoBackUp(saves, backups, day.AddDays(i), "daily", 3);
                List<string> left = new List<string>();
                foreach (string e in Directory.GetFileSystemEntries(backups)) left.Add(Path.GetFileName(e));
                left.Sort(StringComparer.Ordinal);
                Same("no data: backups pruned to the last 3 automatic ones", string.Join(" ", left.ToArray()) + " " + Directory.Exists(hand) + " " + Directory.Exists(change),
                    "saves-20261201-090100 saves-20261201-090200-before-import saves-20261202-090000-daily saves-20261202-090000-daily.settings.ini saves-20261203-090000-daily saves-20261203-090000-daily.settings.ini saves-20261204-090000-daily saves-20261204-090000-daily.settings.ini True True");
                Same("no data: the automatic backups show in Restore", Saves.Backups(backups).Find(b => b.Path.EndsWith("-daily")).Why, "daily");
            }
            finally { Directory.Delete(root, true); }

            // A partial data\: only what is missing is made, what is there stays byte for byte.
            string part = Temp("nodata-part"), pdata = Path.Combine(part, "data"), ptitle = Path.Combine(pdata, Settings.TitleId);
            string pini = Path.Combine(ptitle, "settings.ini"), psaves = Path.Combine(ptitle, "saves");
            try
            {
                // Saves but no settings.ini: settings.ini written, the saves untouched.
                MakeSave(psaves, "SARC0000", "Company Cars", "first", 1);
                string savesBefore = Snapshot(psaves);
                Seed.Result r = Seed.Data(pdata, pdata, Seed.BuiltInIni());
                Same("partial data: saves only, settings.ini made", r.BuiltIn + " " + (File.ReadAllText(pini) == Seed.BuiltInIni()) + " " + (Snapshot(psaves) == savesBefore), "True True True");
                // settings.ini but no saves folder: the saves folder made, settings.ini untouched.
                Directory.Delete(psaves, true);
                File.WriteAllText(pini, "upscaler = dlss\r\n");
                r = Seed.Data(pdata, pdata, Seed.BuiltInIni());
                Same("partial data: settings only, saves folder made", r.BuiltIn + " " + File.ReadAllText(pini).Trim() + " " + Directory.Exists(psaves) + " " + (r.Error == null), "False upscaler = dlss True True");
            }
            finally { Directory.Delete(part, true); }
        }
    }
}
