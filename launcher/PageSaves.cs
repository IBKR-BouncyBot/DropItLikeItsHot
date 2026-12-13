// The Saves tab (1.4, the save manager): the game's save slots with the label the game gave each (the mission's name,
// "(Autosave) ..."), date and size, the newest marked; per slot Play this save (how: the game's Load menu), Export,
// Duplicate, Copy from another folder (another saves folder's slots, picked, into free slots here), Delete (into the
// backups, never gone) and a note of the player's own; save sets (named groups of saves, switched with a backup first);
// Back up all, Restore a backup, Import (a zip or a folder, refused unless it is laid out
// as the game's saves are) and Open saves folder (owner 12-12: Bring saves from another build is gone; Copy from another
// folder is the one way in here, Settings > Game & Folders > Bring over the whole folder's). Every change makes a backup of all
// the saves first (Saves.cs). Nothing while larp runs. Side by side on a wide window.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

namespace Larp
{
    partial class MainForm
    {
        CardStack slotsCard;
        ListBox slotList;
        List<Saves.Slot> shownSlots = new List<Saves.Slot>();
        Label setLine;

        string SavesDir() { return Saves.In(Settings.DataDir(store)); }

        // The save set in use (launcher.ini save_set; Main until another is put in).
        string ActiveSet() { string s = store.Get("save_set", ""); return s.Length > 0 ? s : Saves.DefaultSet; }

        static string NoteKey(string set, string slot) { return "save_note." + set + "." + slot; }

        // Why the saves can't be changed now (null: they can): larp is running.
        string SavesLocked()
        {
            return game != null || precompiling != null || CpuLevel.Running() ? "larp is running: saves are changed only while the game is closed." : null;
        }

        partial void PageSaves()
        {
            const string closed = " Not while the game runs.";
            // ---- the set and the folder ----
            CardStack actions = new CardStack();
            actions.Gap = 10;
            setLine = Theme.Label("", Theme.Strong, Theme.Text);
            ButtonRow setButtons = Buttons(
                Do("Switch set…", SwitchSet, "Puts another save set's saves in the game's saves folder. The saves there now are backed up first, then kept in their own set: nothing is deleted." + closed),
                Do("New set…", NewSet, "Makes a save set: empty (a fresh start), or a copy of the saves there now. Sets are kept in %LOCALAPPDATA%\\dilih-stable\\save-sets." + closed));
            setButtons.Same = false; setButtons.Min = 120;
            ButtonRow buttons = Buttons(
                Do("Back up all", BackUpSaves, "Copies every save into a new folder of the backups folder (%LOCALAPPDATA%\\dilih-stable\\backups). Nothing is changed."),
                Do("Restore a backup…", RestoreSaves, "Puts a backup's saves in place of the ones there now (or one slot's backup back beside them), after asking. The saves there now are backed up first: nothing is deleted." + closed),
                Do("Import…", ImportSave, "Brings in a save from a zip (as Export makes) or a folder. It is checked first: anything not laid out as the game's saves are is refused, so the game never ignores your saves. The saves there now are backed up first." + closed),
                Do("Open saves folder", delegate { OpenFolder(SavesDir()); }, "The game's saves, in Explorer."));
            buttons.Same = false;
            buttons.Min = 140;
            Label where = Theme.Label("", Theme.Small, Theme.Dim);
            where.AutoSize = true;
            Label backups = Theme.Label("Backups go to: " + Saves.BackupsDir, Theme.Small, Theme.Dim);
            Button openBackups = Do("Open…", delegate { Directory.CreateDirectory(Saves.BackupsDir); OpenFolder(Saves.BackupsDir); }, "The backups folder, in Explorer.");
            actions.Add(setLine, setButtons, Section("Saves"), buttons, where, new SideBySideRight(backups, openBackups));

            // ---- the slots ----
            slotsCard = new CardStack();
            slotsCard.Gap = 8;
            Label count = Theme.Label("", Theme.Strong, Theme.Text);
            slotList = new ListBox();
            slotList.AccessibleName = "Save slots";
            slotList.BorderStyle = BorderStyle.None; slotList.BackColor = Theme.Panel; slotList.ForeColor = Theme.Text; slotList.Font = Theme.Body;
            slotList.IntegralHeight = false; slotList.Height = Theme.S(240);
            slotList.HandleCreated += delegate { Theme.DarkScroll(slotList); };
            Label slotNote = Theme.Label("", Theme.Small, Theme.Dim);
            slotNote.AutoSize = true;
            slotList.SelectedIndexChanged += delegate { slotNote.Text = SlotText(Selected(), true); Relayout(); };
            ButtonRow slotButtons = Buttons(
                Do("Play this save…", PlaySave, "How to play the slot picked: the game's Continue takes your newest save; any other is loaded from the game's own Load menu (the launcher never changes a save)."),
                Do("Export…", ExportSave, "The slot picked into a zip you choose (to keep, or for another PC). Nothing is changed."),
                Do("Duplicate", DuplicateSave, "A copy of the slot picked in the first free slot (the saves are backed up first)." + closed),
                Do("Copy from another folder…", CopySlotsIn, "Save slots from another folder (an older dilih-stable or larp-dilih folder, its data folder, a backup or a save set): pick the slots, and each is copied into a free slot here. Nothing is replaced, nothing in the other folder changes, and the saves here are backed up first." + closed),
                Do("Delete…", DeleteSave, "Moves the slot picked into the backups folder, after a backup of all: Restore a backup puts it back." + closed),
                Do("Note…", NoteSave, "A note of your own on the slot picked, shown here only (kept in the launcher's settings, not in the save)."));
            slotButtons.Same = false; slotButtons.Min = 100;
            Label profile = Theme.Label("The game's profile (Player, SettingsProfileSettings) stays with the saves: backups, sets and Back up all take it too.", Theme.Small, Theme.Faint);
            profile.AutoSize = true;
            slotsCard.Add(count, slotList, slotNote, slotButtons, profile);
            refreshers.Add(delegate { count.Text = shownSlots.Count == 0 ? "No saves yet" : shownSlots.Count + " save slot" + (shownSlots.Count == 1 ? "" : "s") + " (newest first)"; });

            Columns both = new Columns();
            both.Controls.Add(actions);
            both.Controls.Add(slotsCard);
            AddTab("Saves", "Your save slots: which to play, exported, imported, copied, in sets of their own; backed up first, never deleted.", false,
                delegate { return ActiveSet() == Saves.DefaultSet ? "" : ActiveSet(); }, ListSaves, both);
            refreshers.Add(delegate
            {
                where.Text = "Saves: " + SavesDir();
                int others = Saves.Sets(Saves.SetsDir, ActiveSet()).Count - 1;
                setLine.Text = "Save set: " + ActiveSet() + (others > 0 ? " (" + others + " other" + (others == 1 ? "" : "s") + ")" : "");
            });
            ListSaves();
        }

        Saves.Slot Selected() { return slotList == null || slotList.SelectedIndex < 0 || slotList.SelectedIndex >= shownSlots.Count ? null : shownSlots[slotList.SelectedIndex]; }

        // A slot's line: the game's label, date and size, the newest marked; `full`: with its slot, note and autosave.
        string SlotText(Saves.Slot s, bool full)
        {
            if (s == null) return "";
            bool newest = shownSlots.Count > 0 && shownSlots[0] == s;
            string note = store.Get(NoteKey(ActiveSet(), s.Name), "");
            if (!full)
                return (newest ? "\u2605 " : "   ") + s.Shown + "   \u00b7   " + s.When.ToString("yyyy-MM-dd HH:mm") + "   \u00b7   " + Saves.Bytes(s.Size) + (note.Length > 0 ? "   \u00b7   " + note : "");
            return s.Shown + " \u2014 slot " + s.Name.Substring(4) + (s.Autosave ? " (the game's autosave)" : "") + ", written " + s.When.ToString("yyyy-MM-dd HH:mm") + ", " + Saves.Bytes(s.Size)
                + (newest ? ". The newest: the game's Continue loads this." : ".") + (note.Length > 0 ? "\nYour note: " + note : "");
        }

        // The game's slots, newest first.
        void ListSaves()
        {
            if (slotList == null) return;
            string picked = Selected() == null ? null : Selected().Path;
            shownSlots = Saves.List(SavesDir()).FindAll(s => s.IsSlot);
            slotList.BeginUpdate();
            slotList.Items.Clear();
            foreach (Saves.Slot s in shownSlots) slotList.Items.Add(SlotText(s, false));
            slotList.EndUpdate();
            int at = picked == null ? 0 : Math.Max(0, shownSlots.FindIndex(s => s.Path == picked));
            if (shownSlots.Count > 0) slotList.SelectedIndex = Math.Min(at, shownSlots.Count - 1);
            foreach (Action a in refreshers) a();
            Relayout();
        }

        void OpenFolder(string dir)
        {
            try
            {
                if (!Directory.Exists(dir)) { Say("Not there yet: " + dir); return; }
                Process.Start("explorer.exe", "\"" + dir + "\"");
            }
            catch (Exception e) { Say("The folder could not be opened: " + e.Message, true); }
        }

        // A change to the saves: refused with the reason while larp runs; else `work` (which backs up first), its line
        // said, the list again.
        void ChangeSaves(string title, Func<string> work)
        {
            string locked = SavesLocked();
            if (locked != null) { Ask.Tell(this, title, locked); return; }
            try { string said = work(); if (said != null) { Store.Note("saves: " + said); Say(said); } }
            catch (Exception e) { Say(title + ": not done (" + e.Message + ")", true); }
            ListSaves();
        }

        void BackUpSaves()
        {
            try { Say("Saves backed up: " + Saves.BackUp(SavesDir(), Saves.BackupsDir, DateTime.Now, null)); }
            catch (Exception e) { Say("The saves were not backed up: " + e.Message, true); }
        }

        void RestoreSaves()
        {
            if (SavesLocked() != null) { Ask.Tell(this, "Restore a backup", SavesLocked()); return; }
            List<Saves.Backup> list = Saves.Backups(Saves.BackupsDir, Saves.OldBackupsDir);
            if (list.Count == 0) { Ask.Tell(this, "Restore a backup", "There are no backups yet: Back up all makes one, and every change here makes one first."); return; }
            Saves.Backup picked = PickBackup(list);
            if (picked == null) return;
            bool one = Saves.OneSlot(picked);
            if (!Ask.Show(this, new Question
                {
                    Title = "Restore a backup",
                    Does = one ? "Puts the slot of " + picked.When.ToString("yyyy-MM-dd HH:mm") + " (" + picked.Why + ") back beside your saves." : "Puts the saves of " + picked.When.ToString("yyyy-MM-dd HH:mm") + " in place of the ones there now.",
                    Why = "The saves there now are backed up first: nothing is deleted.",
                    Changes = one ? "That slot \u2192 back in the game's saves\nThe saves there now \u2192 a new backup (before put back)" : "The game's saves \u2192 the backup's (" + picked.Files + " files, " + Saves.Bytes(picked.Size) + ")\nThe saves there now \u2192 a new backup (before restore)",
                    Undo = one ? "Delete the slot again" : "Restore the \"before restore\" backup", Details = picked.Path + "\n\u2192 " + SavesDir(),
                    Go = "Restore", Stay = "Cancel", Warning = true
                })) return;
            ChangeSaves("Restore a backup", delegate
            {
                if (one) return "Put back from " + picked.When.ToString("yyyy-MM-dd HH:mm") + ": " + string.Join(", ", Saves.PutBack(picked.Path, SavesDir(), Saves.BackupsDir, DateTime.Now).ToArray()) + ".";
                string kept = Saves.Restore(picked.Path, SavesDir(), Saves.BackupsDir, DateTime.Now);
                return "Saves restored from " + picked.When.ToString("yyyy-MM-dd HH:mm") + (kept != null ? "; the saves there before are kept in " + kept : "") + ".";
            });
        }

        // Play this save: the newest one is what the game's Continue loads; any other is loaded from the game's Load menu.
        // The launcher does not make a slot "newest": the game keeps the time of each save inside the save itself, which
        // the launcher never changes (a file's date would not move the game's Continue).
        void PlaySave()
        {
            Saves.Slot s = Selected();
            if (s == null) { Say("Pick a slot first."); return; }
            Ask.Tell(this, "Play this save", PlayText(s, shownSlots.Count > 0 && shownSlots[0] == s));
        }

        public static string PlayText(Saves.Slot s, bool newest)
        {
            return newest
                ? "\"" + s.Shown + "\" is your newest save: the game's Continue loads it. Press Play."
                : "Press Play, then in the game open Load Game in its menus and pick \"" + s.Shown + "\" (" + s.When.ToString("yyyy-MM-dd HH:mm") + "). "
                  + "The game's Continue always takes your newest save, and the game keeps each save's time inside the save, which the launcher never changes. Once you save in the game, that save is the newest.";
        }

        void ExportSave()
        {
            Saves.Slot s = Selected();
            if (s == null) { Say("Pick a slot first."); return; }
            using (SaveFileDialog d = new SaveFileDialog())
            {
                d.Title = "Export the save";
                d.Filter = "Zip files (*.zip)|*.zip";
                d.FileName = "dilih-stable-save-" + System.Text.RegularExpressions.Regex.Replace(s.Shown, @"[^A-Za-z0-9 _-]", "").Trim().Replace(' ', '-') + "-" + s.When.ToString("yyyyMMdd-HHmm") + ".zip";
                if (d.ShowDialog(this) != DialogResult.OK) return;
                try { Saves.Export(SavesDir(), s, d.FileName); Say("Exported \"" + s.Shown + "\" to " + d.FileName + "."); }
                catch (Exception e) { Say("The save was not exported: " + e.Message, true); }
            }
        }

        void ImportSave()
        {
            if (SavesLocked() != null) { Ask.Tell(this, "Import", SavesLocked()); return; }
            string path = null;
            int how = Ask.Choose(this, "Import", "Import a save from a zip (as Export makes) or from a folder?", "A zip\u2026", "A folder\u2026", "Cancel");
            if (how == 0)
                using (OpenFileDialog d = new OpenFileDialog { Title = "A save to import", Filter = "Zip files (*.zip)|*.zip" }) { if (d.ShowDialog(this) == DialogResult.OK) path = d.FileName; }
            else if (how == 1)
                using (FolderBrowserDialog d = new FolderBrowserDialog { Description = "The save's folder (a <slot>~<number> folder, or a folder holding saves).", ShowNewFolderButton = false }) { if (d.ShowDialog(this) == DialogResult.OK) path = d.SelectedPath; }
            if (path == null) return;
            Saves.Import im;
            try
            {
                string user, config;
                Saves.Home(SavesDir(), out user, out config);
                im = Saves.Check(Saves.Read(path), user, config);
            }
            catch (Exception e) { Ask.Tell(this, "Import", "That can't be read as a save: " + e.Message); return; }
            if (im.Why != null) { Ask.Tell(this, "Import refused", im.Why + "\n\nNothing was changed: your saves are as they were."); return; }
            List<string> there = im.Containers.FindAll(c => Directory.Exists(Path.Combine(SavesDir(), c)));
            if (!Ask.Show(this, new Question
                {
                    Title = "Import", Does = "Brings in " + im.Containers.Count + " save" + (im.Containers.Count == 1 ? "" : "s") + " from " + Path.GetFileName(path) + ".",
                    Why = "It is laid out as the game's saves are. The saves there now are backed up first.",
                    Changes = (there.Count > 0 ? "Replaced (kept in a backup): " + string.Join(", ", there.ConvertAll(c => Path.GetFileName(c)).ToArray()) + "\n" : "") + "New in the game's saves: " + string.Join(", ", im.Containers.ConvertAll(c => Path.GetFileName(c)).ToArray()),
                    Undo = "Restore a backup (before import)", Go = "Import", Stay = "Cancel", Warning = there.Count > 0
                })) return;
            ChangeSaves("Import", delegate { return "Imported: " + string.Join(", ", Saves.Put(SavesDir(), im, Saves.BackupsDir, DateTime.Now).ConvertAll(c => Path.GetFileName(c)).ToArray()) + "."; });
        }

        void DuplicateSave()
        {
            Saves.Slot s = Selected();
            if (s == null) { Say("Pick a slot first."); return; }
            string free = Saves.FreeSlot(s);
            if (free == null) { Ask.Tell(this, "Duplicate", "Every slot is in use (0 to 14): delete or export one first."); return; }
            ChangeSaves("Duplicate", delegate { Saves.Duplicate(SavesDir(), s, free, Saves.BackupsDir, DateTime.Now); return "\"" + s.Shown + "\" copied to slot " + free.Substring(4) + " (the saves were backed up first)."; });
        }

        // Copy from another folder: the slots of another saves folder, picked, each copied into a free slot here
        // (Saves.CopyIn, after a backup of all). Ported from Nipeno's launcher 1.3.4 (Copy save slots from another
        // folder), which copied every slot over the ones of the same name; here only into free slots, never over one.
        void CopySlotsIn()
        {
            const string title = "Copy save slots";
            if (SavesLocked() != null) { Ask.Tell(this, title, SavesLocked()); return; }
            string dir = null;
            using (FolderBrowserDialog d = new FolderBrowserDialog { Description = "The folder to copy save slots from: an older dilih-stable or larp-dilih folder, its data folder, a backup or a save set.", ShowNewFolderButton = false })
                if (d.ShowDialog(this) == DialogResult.OK) dir = d.SelectedPath;
            if (dir == null) return;
            string from = Saves.FindIn(dir);
            if (from == null) { Ask.Tell(this, title, "No save slots were found in " + dir + " (looked in data\\7952987A\\saves, 7952987A\\saves, saves and the folder itself). Pick the other version's folder itself."); return; }
            if (Saves.SameFolder(from, SavesDir())) { Ask.Tell(this, title, "That is the game's own saves folder here: Duplicate copies a slot within it."); return; }
            List<Saves.Slot> theirs = Saves.List(from).FindAll(s => s.IsSlot);
            List<string> free = Saves.FreeSlots(Saves.HomeConfig(SavesDir()));
            if (free.Count == 0) { Ask.Tell(this, title, "Every slot here is in use (0 to 14): delete or export one first."); return; }
            List<int> picked = PickMany(title, "Which slots? (" + free.Count + " free here)", theirs.ConvertAll(s => s.Shown + "   \u00b7   " + s.When.ToString("yyyy-MM-dd HH:mm") + "   \u00b7   " + Saves.Bytes(s.Size)).ToArray());
            if (picked == null || picked.Count == 0) return;
            if (picked.Count > free.Count) { Ask.Tell(this, title, "Only " + free.Count + " slot" + (free.Count == 1 ? " is" : "s are") + " free here: pick fewer, or delete or export some first."); return; }
            List<Saves.Slot> chosen = picked.ConvertAll(i => theirs[i]);
            List<string> lines = new List<string>();
            for (int i = 0; i < chosen.Count; i++) lines.Add(chosen[i].Shown + " \u2192 slot " + free[i].Substring(4));
            if (!Ask.Show(this, new Question
                {
                    Title = title, Does = "Copies " + chosen.Count + " save slot" + (chosen.Count == 1 ? "" : "s") + " from " + from + " into free slots here.",
                    Why = "Only free slots are used: none of your saves is replaced. The saves here are backed up first, and nothing in the other folder changes.",
                    Changes = string.Join("\n", lines.ToArray()), Undo = "Delete the copies, or Restore a backup (before copy-in)",
                    Details = from + "\n\u2192 " + SavesDir(), Go = "Copy", Stay = "Cancel"
                })) return;
            ChangeSaves(title, delegate { return "Copied: " + string.Join(", ", Saves.CopyIn(SavesDir(), chosen, Saves.BackupsDir, DateTime.Now).ToArray()) + " (the saves were backed up first)."; });
        }

        // A dark list of `lines` to tick any of; the ticked indexes (null: cancelled).
        List<int> PickMany(string title, string head, string[] lines)
        {
            using (Form f = new Form())
            {
                f.Text = title;
                f.FormBorderStyle = FormBorderStyle.FixedDialog;
                f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
                f.StartPosition = FormStartPosition.CenterParent;
                f.BackColor = Theme.Base;
                f.AutoScaleMode = AutoScaleMode.None;
                f.HandleCreated += delegate { Theme.DarkFrame(f.Handle); };
                Label top = Theme.Label(head, Theme.Brand, Theme.Text);
                CheckedListBox box = new CheckedListBox();
                box.BorderStyle = BorderStyle.None; box.BackColor = Theme.Panel; box.ForeColor = Theme.Text; box.Font = Theme.Body;
                box.IntegralHeight = false; box.CheckOnClick = true;
                box.Items.AddRange(lines);
                box.AccessibleName = head;
                box.HandleCreated += delegate { Theme.DarkScroll(box); };
                Button go = Theme.Button("Next", true), cancel = Theme.Button("Cancel", false);
                int pad = Theme.S(20), w = Theme.S(480), bh = Flows.ButtonH;
                top.Location = new Point(pad, pad);
                box.SetBounds(pad, pad + top.PreferredHeight + Theme.S(12), w, Theme.S(240));
                go.SetBounds(pad + w - Theme.S(110), box.Bottom + Theme.S(16), Theme.S(110), bh);
                cancel.SetBounds(go.Left - Theme.S(118), go.Top, Theme.S(110), bh);
                f.ClientSize = new Size(w + 2 * pad, go.Bottom + pad);
                go.Click += delegate { f.DialogResult = DialogResult.OK; f.Close(); };
                cancel.Click += delegate { f.Close(); };
                f.AcceptButton = go; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { top, box, go, cancel });
                if (f.ShowDialog(this) != DialogResult.OK) return null;
                List<int> ticked = new List<int>();
                foreach (int i in box.CheckedIndices) ticked.Add(i);
                return ticked;
            }
        }

        void DeleteSave()
        {
            Saves.Slot s = Selected();
            if (s == null) { Say("Pick a slot first."); return; }
            if (SavesLocked() != null) { Ask.Tell(this, "Delete", SavesLocked()); return; }
            if (!Ask.Show(this, new Question
                {
                    Title = "Delete a save", Does = "Takes \"" + s.Shown + "\" (" + s.When.ToString("yyyy-MM-dd HH:mm") + ") out of the game's saves.",
                    Why = "It is moved into the backups folder, after a backup of all the saves: nothing is deleted.",
                    Changes = "Slot " + s.Name.Substring(4) + " \u2192 the backups folder (deleted " + s.Name + ")",
                    Undo = "Restore a backup: the \"deleted " + s.Name + "\" one puts it back", Go = "Delete", Stay = "Cancel", Warning = true
                })) return;
            ChangeSaves("Delete", delegate { string to = Saves.Delete(SavesDir(), s, Saves.BackupsDir, DateTime.Now); return "\"" + s.Shown + "\" moved to " + to + "."; });
        }

        void NoteSave()
        {
            Saves.Slot s = Selected();
            if (s == null) { Say("Pick a slot first."); return; }
            string text = AskText("Note", "A note of your own on \"" + s.Shown + "\" (shown on this tab only; empty: none).", store.Get(NoteKey(ActiveSet(), s.Name), ""));
            if (text == null) return;
            store.Set(NoteKey(ActiveSet(), s.Name), text.Replace("\r", " ").Replace("\n", " ").Trim());
            SaveStore();
            ListSaves();
        }

        void NewSet()
        {
            if (SavesLocked() != null) { Ask.Tell(this, "New set", SavesLocked()); return; }
            string name = AskText("New save set", "Its name (letters, digits, spaces, '-', '_'):", "");
            if (name == null) return;
            name = Saves.SetName(name);
            if (name.Length == 0 || name.Equals(ActiveSet(), StringComparison.OrdinalIgnoreCase)) { Ask.Tell(this, "New set", "Give it a name of its own."); return; }
            int how = Ask.Choose(this, "New save set", "Start \"" + name + "\" empty (a fresh start) or as a copy of the saves of \"" + ActiveSet() + "\" now? The set in use stays " + ActiveSet() + ": Switch set\u2026 puts the new one in.", "Empty", "A copy", "Cancel");
            if (how != 0 && how != 1) return;
            ChangeSaves("New set", delegate { Saves.NewSet(Saves.SetsDir, name, SavesDir(), how == 1); return "Save set \"" + name + "\" made" + (how == 1 ? " as a copy of " + ActiveSet() : " (empty)") + ". Switch set\u2026 puts it in."; });
        }

        void SwitchSet()
        {
            if (SavesLocked() != null) { Ask.Tell(this, "Switch set", SavesLocked()); return; }
            List<string> sets = Saves.Sets(Saves.SetsDir, ActiveSet());
            if (sets.Count < 2) { Ask.Tell(this, "Switch set", "There is only \"" + ActiveSet() + "\": New set\u2026 makes another."); return; }
            List<string> others = sets.GetRange(1, sets.Count - 1);
            int at = PickIndex("Switch save set", "Switch to which save set?", others.ToArray());
            if (at < 0) return;
            string to = others[at], active = ActiveSet();
            if (!Ask.Show(this, new Question
                {
                    Title = "Switch save set", Does = "Puts the saves of \"" + to + "\" in the game's saves folder.",
                    Why = "The saves there now are backed up first, then kept as the set \"" + active + "\": nothing is deleted.",
                    Changes = "The game's saves \u2192 those of \"" + to + "\"\nThe saves there now \u2192 the set \"" + active + "\" (and a backup)",
                    Undo = "Switch set back to \"" + active + "\"", Go = "Switch", Stay = "Cancel"
                })) return;
            ChangeSaves("Switch set", delegate
            {
                Saves.Switch(SavesDir(), Saves.SetsDir, active, to, Saves.BackupsDir, DateTime.Now);
                store.Set("save_set", to);
                SaveStore();
                Fill();
                return "Save set \"" + to + "\" in use; \"" + active + "\" is kept in " + Path.Combine(Saves.SetsDir, active) + ".";
            });
        }

        // A one-line text asked for (null: cancelled).
        string AskText(string title, string text, string value)
        {
            using (Form f = new Form())
            {
                f.Text = title;
                f.FormBorderStyle = FormBorderStyle.FixedDialog; f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
                f.StartPosition = FormStartPosition.CenterParent; f.BackColor = Theme.Base; f.AutoScaleMode = AutoScaleMode.None;
                f.HandleCreated += delegate { Theme.DarkFrame(f.Handle); };
                int pad = Theme.S(20), w = Theme.S(420), bh = Flows.ButtonH;
                Label said = Theme.Label(text, Theme.Body, Theme.Text);
                said.MaximumSize = new Size(w, 0);
                said.Location = new Point(pad, pad);
                FieldBox box = new FieldBox(false);
                Speak.Name(box.Box, title, text);
                box.Box.Text = value;
                box.SetBounds(pad, pad + said.PreferredSize.Height + Theme.S(12), w, Math.Max(Theme.S(32), Theme.Body.Height + Theme.S(14)));
                Button go = Theme.Button("OK", true), cancel = Theme.Button("Cancel", false);
                go.SetBounds(pad + w - Theme.S(110), box.Bottom + Theme.S(16), Theme.S(110), bh);
                cancel.SetBounds(go.Left - Theme.S(118), go.Top, Theme.S(110), bh);
                f.ClientSize = new Size(w + 2 * pad, go.Bottom + pad);
                go.Click += delegate { f.DialogResult = DialogResult.OK; f.Close(); };
                cancel.Click += delegate { f.Close(); };
                f.AcceptButton = go; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { said, box, go, cancel });
                return f.ShowDialog(this) == DialogResult.OK ? box.Box.Text : null;
            }
        }

        // A list of the backups to pick one from (null: cancelled).
        Saves.Backup PickBackup(List<Saves.Backup> list)
        {
            string[] lines = list.ConvertAll(b => b.When.ToString("yyyy-MM-dd HH:mm") + "   " + b.Files + " files, " + Saves.Bytes(b.Size) + (b.Why.Length > 0 ? "   (" + b.Why + ")" : "")).ToArray();
            int at = PickIndex("Restore a backup", "Which backup?", lines);
            return at < 0 ? null : list[at];
        }

        // A dark list of `lines` to pick one from; its index (-1: cancelled).
        int PickIndex(string title, string head, string[] lines)
        {
            using (Form f = new Form())
            {
                f.Text = title;
                f.FormBorderStyle = FormBorderStyle.FixedDialog;
                f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
                f.StartPosition = FormStartPosition.CenterParent;
                f.BackColor = Theme.Base;
                f.AutoScaleMode = AutoScaleMode.None;
                f.HandleCreated += delegate { Theme.DarkFrame(f.Handle); };
                Label top = Theme.Label(head, Theme.Brand, Theme.Text);
                ListBox box = new ListBox();
                box.AccessibleName = head;
                box.BorderStyle = BorderStyle.None; box.BackColor = Theme.Panel; box.ForeColor = Theme.Text; box.Font = Theme.Body;
                box.IntegralHeight = false;
                box.Items.AddRange(lines);
                box.SelectedIndex = 0;
                Button go = Theme.Button("Next", true), cancel = Theme.Button("Cancel", false);
                int pad = Theme.S(20), w = Theme.S(440), bh = Flows.ButtonH;
                top.Location = new Point(pad, pad);
                box.SetBounds(pad, pad + top.PreferredHeight + Theme.S(12), w, Theme.S(200));
                go.SetBounds(pad + w - Theme.S(110), box.Bottom + Theme.S(16), Theme.S(110), bh);
                cancel.SetBounds(go.Left - Theme.S(118), go.Top, Theme.S(110), bh);
                f.ClientSize = new Size(w + 2 * pad, go.Bottom + pad);
                go.Click += delegate { f.DialogResult = DialogResult.OK; f.Close(); };
                cancel.Click += delegate { f.Close(); };
                box.DoubleClick += delegate { f.DialogResult = DialogResult.OK; f.Close(); };
                f.AcceptButton = go; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { top, box, go, cancel });
                return f.ShowDialog(this) == DialogResult.OK ? box.SelectedIndex : -1;
            }
        }
    }

    // A line at the left and a button at the right of it.
    class SideBySideRight : Panel, IFlow
    {
        readonly Label left;
        readonly Button right;

        public SideBySideRight(Label left, Button right)
        {
            BackColor = Color.Transparent;
            this.left = left; this.right = right;
            Controls.Add(left); Controls.Add(right);
        }

        public int Flow(int width)
        {
            int bw = Math.Max(Theme.S(96), ButtonRow.Natural(right));
            left.MaximumSize = new Size(Math.Max(Theme.S(60), width - bw - Theme.S(12)), 0);
            int h = Math.Max(Flows.ButtonH, left.PreferredSize.Height);
            left.Location = new Point(0, (h - left.PreferredSize.Height) / 2);
            right.SetBounds(width - bw, (h - Flows.ButtonH) / 2, bw, Flows.ButtonH);
            Size = new Size(width, h);
            return h;
        }
    }
}
