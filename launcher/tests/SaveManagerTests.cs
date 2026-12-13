// The save manager (1.4): slots read from larp's save containers made here in temporary folders (the layout of
// crates\larp-hle\src\modules\xgamesave.rs), the label from the header blob, Play this save changing nothing, delete into
// the backups and put back, duplicate, export and import (a bad layout refused, #350), and save sets switched with a
// backup first and no file lost.
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Text;

namespace Larp
{
    static partial class LauncherTests
    {
        const string SaveUser = "0009000000000001", SaveConfig = "00000000-0000-0000-0000-00007952987a";

        static byte[] ManifestOf(params string[] names)
        {
            using (MemoryStream b = new MemoryStream())
            {
                foreach (string n in names) { byte[] t = Encoding.UTF8.GetBytes(n); b.Write(BitConverter.GetBytes(t.Length), 0, 4); b.Write(t, 0, t.Length); }
                return b.ToArray();
            }
        }

        // A container as larp writes it: v1\manifest, v1\0 (the data), v1\1 (the header: 36 bytes, then the label in UTF-16).
        static string MakeSave(string saves, string name, string label, string data, int daysAgo)
        {
            string v = Path.Combine(Path.Combine(Path.Combine(Path.Combine(saves, SaveUser), SaveConfig), Saves.ContainerFolder(name)), "v1");
            Directory.CreateDirectory(v);
            File.WriteAllText(Path.Combine(v, "0"), data);
            byte[] header = new byte[296];
            header[0] = 6;
            byte[] text = Encoding.Unicode.GetBytes(label);
            Array.Copy(text, 0, header, 36, Math.Min(text.Length, 200));
            File.WriteAllBytes(Path.Combine(v, "1"), header);
            File.WriteAllBytes(Path.Combine(v, "manifest"), ManifestOf(name, name, "Save Game Data", "Save Game Header"));
            foreach (string f in Directory.GetFiles(v)) File.SetLastWriteTime(f, DateTime.Now.AddDays(-daysAgo));
            return Path.GetDirectoryName(v);
        }

        static string Snapshot(string dir)
        {
            List<string> lines = new List<string>();
            if (Directory.Exists(dir))
                foreach (string f in Directory.GetFiles(dir, "*", SearchOption.AllDirectories))
                    lines.Add(f.Substring(dir.Length) + "=" + Seed.Sha(f) + "@" + File.GetLastWriteTimeUtc(f).Ticks);
            lines.Sort(StringComparer.Ordinal);
            return string.Join("\n", lines.ToArray());
        }

        static void SaveManagerTests()
        {
            // larp's folder names (the harness's own saves have these): FNV-1a of the exact name.
            Same("save manager: container folders", Saves.ContainerFolder("SARC0015") + " " + Saves.ContainerFolder("Player") + " " + Saves.ContainerFolder("SettingsProfileSettings"),
                "SARC0015~f3ad35e1a05a7da0 Player~333dc56ddffd8ea0 SettingsProfileSettings~0b4e25fca06268d0");
            Same("save manager: header labels", Saves.HeaderLabel(new byte[296]) + "|" + Saves.HeaderLabel(Encoding.Unicode.GetBytes("\u0001ab\u0000Company Cars\u0000xyz")), "|Company Cars");
            Same("save manager: manifests", (Saves.Manifest(ManifestOf("a")) == null) + " " + (Saves.Manifest(new byte[] { 9, 0, 0, 0, 1 }) == null) + " " + Saves.Manifest(ManifestOf("SARC0001", "SARC0001", "x")).Count, "True True 3");

            string root = Temp("savemgr"), saves = Path.Combine(root, @"data\7952987A\saves"), backups = Path.Combine(root, "backups"), sets = Path.Combine(root, "save-sets");
            try
            {
                MakeSave(saves, "Player", "Player", "profile", 5);
                MakeSave(saves, "SARC0000", "Company Cars", "first", 3);
                string autosave = MakeSave(saves, "SARC0015", "(Autosave) Hard Drive", "second", 1);
                // A newer version cut short (no blob) does not hide the complete one.
                Directory.CreateDirectory(Path.Combine(autosave, "v2"));
                File.WriteAllBytes(Path.Combine(autosave, @"v2\manifest"), ManifestOf("SARC0015", "SARC0015", "Save Game Data", "Save Game Header"));
                List<Saves.Slot> slots = Saves.List(saves).FindAll(s => s.IsSlot);
                Same("save manager: slots and labels, newest first", string.Join(" | ", slots.ConvertAll(s => s.Name + " " + s.Shown + " " + Path.GetFileName(s.Version)).ToArray()),
                    "SARC0015 (Autosave) Hard Drive v1 | SARC0000 Company Cars v1");
                // A slot without a readable label: its number.
                Same("save manager: no label", new Saves.Slot { Name = "SARC0003", Label = "" }.Shown, "Slot 0003");

                // Play this save: nothing changes; the newest is Continue's, another one is loaded from the game's menu.
                string before = Snapshot(saves);
                string newest = MainForm.PlayText(slots[0], true), other = MainForm.PlayText(slots[1], false);
                Same("save manager: play this save changes nothing", (Snapshot(saves) == before) + " " + newest.Contains("Continue loads it") + " " + other.Contains("Load Game") + " " + other.Contains("Company Cars"), "True True True True");

                // Duplicate: the first free slot, its blobs as they were, a backup first.
                DateTime now = new DateTime(2026, 12, 11, 16, 0, 0);
                string free = Saves.FreeSlot(slots[1]);
                string copy = Saves.Duplicate(saves, slots[1], free, backups, now);
                Saves.Slot dup = Saves.List(saves).Find(s => s.Name == free);
                Same("save manager: duplicate", free + " " + Path.GetFileName(copy) + " " + dup.Shown + " " + File.ReadAllText(Path.Combine(dup.Version, "0")) + " " + Saves.Backups(backups).Exists(b => b.Why == "before duplicate"),
                    "SARC0001 SARC0001~f3a9b5e1a0576e49 Company Cars first True");

                // Export, then delete (moved into the backups after a backup of all), then import the export back.
                string zip = Path.Combine(root, "export.zip");
                Saves.Export(saves, slots[1], zip);
                string gone = Saves.Delete(saves, slots[1], backups, now.AddMinutes(1));
                Same("save manager: delete moves it into the backups", Directory.Exists(slots[1].Path) + " " + File.Exists(Path.Combine(gone, @"v1\0")) + " " + gone.StartsWith(backups)
                    + " " + Saves.Backups(backups).Exists(b => b.Why == "before delete") + " " + Saves.Backups(backups).Exists(b => b.Why == "deleted SARC0000" && Saves.OneSlot(b)), "False True True True True");
                Saves.Import im = Saves.Check(Saves.Read(zip), SaveUser, SaveConfig);
                Same("save manager: an export imports", (im.Why ?? "ok") + " " + string.Join(",", im.Containers.ConvertAll(c => Path.GetFileName(c)).ToArray()), "ok SARC0000~f3a9b4e1a0576c96");
                Saves.Put(saves, im, backups, now.AddMinutes(2));
                Same("save manager: imported", Saves.List(saves).Exists(s => s.Name == "SARC0000" && s.Shown == "Company Cars").ToString(), "True");
                // Put back the deleted one: refused while a slot of that name is there.
                Saves.Backup deleted = Saves.Backups(backups).Find(b => b.Why == "deleted SARC0000");
                string refused = "no";
                try { Saves.PutBack(deleted.Path, saves, backups, now.AddMinutes(3)); } catch (InvalidOperationException) { refused = "refused"; }
                Same("save manager: put back over a slot refused", refused, "refused");

                // Imports that are not laid out as the game's saves are refused before anything changes (#350).
                before = Snapshot(saves);
                Func<string, byte[], string> bad = (path, bytes) => Saves.Check(new List<KeyValuePair<string, byte[]>> { new KeyValuePair<string, byte[]>(path, bytes) }, SaveUser, SaveConfig).Why ?? "ok";
                byte[] mf = ManifestOf("SARC0002", "SARC0002", "Save Game Data");
                Same("save manager: loose files refused", bad("saves/SARC0002/data.bin", new byte[4]).Contains("not part of a save").ToString(), "True");
                Same("save manager: wrong folder name refused", bad("SARC0002~0000000000000000/v1/manifest", mf).Contains("not the folder").ToString(), "True");
                Same("save manager: missing blob refused", bad(Saves.ContainerFolder("SARC0002") + "/v1/manifest", mf).Contains("lacks its file 0").ToString(), "True");
                List<KeyValuePair<string, byte[]>> extra = new List<KeyValuePair<string, byte[]>> {
                    new KeyValuePair<string, byte[]>(Saves.ContainerFolder("SARC0002") + "/v1/manifest", mf),
                    new KeyValuePair<string, byte[]>(Saves.ContainerFolder("SARC0002") + "/v1/0", new byte[3]),
                    new KeyValuePair<string, byte[]>(Saves.ContainerFolder("SARC0002") + "/v1/1", new byte[3]) };
                Same("save manager: unnamed file refused", (Saves.Check(extra, SaveUser, SaveConfig).Why ?? "ok").Contains("does not name").ToString(), "True");
                extra.RemoveAt(2);
                Saves.Import good = Saves.Check(extra, SaveUser, SaveConfig);
                Same("save manager: a bare container goes to the saves' user and configuration", (good.Why ?? "ok") + " " + good.Containers[0], "ok " + SaveUser + "\\" + SaveConfig + "\\" + Saves.ContainerFolder("SARC0002"));
                string refusedPut = "no";
                try { Saves.Put(saves, Saves.Check(new List<KeyValuePair<string, byte[]>> { new KeyValuePair<string, byte[]>("x/y", new byte[1]) }, SaveUser, SaveConfig), backups, now); }
                catch (InvalidOperationException) { refusedPut = "refused"; }
                Same("save manager: a refused import changes nothing", refusedPut + " " + (Snapshot(saves) == before), "refused True");
                // A folder picked at a container imports too (its own name is the path's first part).
                Same("save manager: a container folder imports", (Saves.Check(Saves.Read(Saves.List(saves).Find(s => s.Name == "SARC0001").Path), SaveUser, SaveConfig).Why ?? "ok"), "ok");

                // Save sets: a new empty set, switched in (a backup first, the saves now kept in their set), and back.
                int files = Directory.GetFiles(saves, "*", SearchOption.AllDirectories).Length;
                Saves.NewSet(sets, "Testing", saves, false);
                Same("save manager: sets", string.Join(",", Saves.Sets(sets, "Main").ToArray()) + " " + Directory.Exists(Path.Combine(sets, @"Testing\saves")), "Main,Testing True");
                string switched = Saves.Switch(saves, sets, "Main", "Testing", backups, now.AddMinutes(4));
                Same("save manager: switched to an empty set", Saves.List(saves).Count + " " + Directory.GetFiles(Path.Combine(sets, @"Main\saves"), "*", SearchOption.AllDirectories).Length + " " + (switched != null && Directory.GetFiles(switched, "*", SearchOption.AllDirectories).Length == files),
                    "0 " + files + " True");
                MakeSave(saves, "SARC0000", "Testing run", "test", 0);
                Saves.Switch(saves, sets, "Testing", "Main", backups, now.AddMinutes(5));
                Same("save manager: switched back, nothing lost", Directory.GetFiles(saves, "*", SearchOption.AllDirectories).Length + " " + Saves.List(saves).Exists(s => s.Shown == "Company Cars")
                    + " " + Saves.List(Path.Combine(sets, @"Testing\saves")).Exists(s => s.Shown == "Testing run") + " " + Directory.Exists(Path.Combine(sets, @"Main\saves")), files + " True True False");
                string same = "no";
                try { Saves.Switch(saves, sets, "Main", "Main", backups, now); } catch (InvalidOperationException) { same = "refused"; }
                Same("save manager: switching to the set in use refused", same, "refused");
                Same("save manager: a copied set", Directory.GetFiles(Path.Combine(Saves.NewSet(sets, "Copy of main", saves, true), "saves"), "*", SearchOption.AllDirectories).Length.ToString(), files.ToString());
                Same("save manager: set names", Saves.SetName(" a/b:c* ") + "|" + Saves.SetName("..."), "abc|");
            }
            finally { Directory.Delete(root, true); }
        }
    }
}
