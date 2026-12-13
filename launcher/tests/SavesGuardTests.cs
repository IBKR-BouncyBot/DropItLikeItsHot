// The saves guards (issue #350, 1.4): the Data folder picker's check and the bug report's saves-tree.txt.
using System;
using System.Collections.Generic;
using System.IO;

namespace Larp
{
    static partial class LauncherTests
    {
        static void SavesGuardTests()
        {
            // The Data folder: the folder that holds 7952987A, never 7952987A, its saves or inside them.
            Func<string, string> data = p => SavesGuard.DataFolderProblem(p) == null ? "ok" : "refused";
            Same("saves guard: data folders", data(@"C:\Games\dilih\data") + " " + data(@"C:\Games\dilih\data\7952987A") + " " + data(@"C:\Games\dilih\data\7952987a\saves")
                + " " + data(@"C:\Games\dilih\data\7952987A\saves\0009000000000001") + " " + data(@"D:\x\saves\0009000000000001\00000000-0000-0000-0000-00007952987a")
                + " " + data(@"D:\old\saves-before") + " " + data(""), "ok refused refused refused refused ok ok");
            string root = Temp("savesguard");
            try
            {
                // A "saves" folder elsewhere that holds a player's folder is a saves folder; an empty one is not.
                string copy = Path.Combine(root, "saves");
                Directory.CreateDirectory(copy);
                Same("saves guard: an empty folder named saves", data(copy), "ok");
                Directory.CreateDirectory(Path.Combine(copy, "0009000000000001"));
                Same("saves guard: a copied saves folder", data(copy), "refused");
                Same("saves guard: the message", SavesGuard.DataFolderProblem(copy).StartsWith("Not taken: ").ToString(), "True");

                // The tree: names only, sorted, folders first, indented; the user name hidden; capped.
                string saves = Path.Combine(root, @"data\7952987A\saves");
                string cfg = Path.Combine(saves, @"0009000000000001\00000000-0000-0000-0000-00007952987a");
                Directory.CreateDirectory(Path.Combine(cfg, @"Player~0123456789abcdef\v2"));
                File.WriteAllText(Path.Combine(cfg, @"Player~0123456789abcdef\v2\manifest"), "secret save bytes");
                File.WriteAllText(Path.Combine(cfg, @"Player~0123456789abcdef\v2\0"), "more");
                Directory.CreateDirectory(Path.Combine(cfg, "SARC0015"));
                Directory.CreateDirectory(Path.Combine(saves, "bob's copy"));
                string tree = SavesGuard.Tree(saves, "bob", 100);
                Same("saves guard: tree", tree, "Names under the data folder's 7952987A\\saves (names only: no contents, no sizes). Folders end in \\.\r\n"
                    + "0009000000000001\\\r\n  00000000-0000-0000-0000-00007952987a\\\r\n    Player~0123456789abcdef\\\r\n      v2\\\r\n        0\r\n        manifest\r\n    SARC0015\\\r\n"
                    + "<user>'s copy\\\r\n");
                Same("saves guard: no contents", tree.Contains("secret").ToString(), "False");
                Same("saves guard: capped", SavesGuard.Tree(saves, "bob", 3).EndsWith("... and 5 more not listed\r\n").ToString(), "True");
                Same("saves guard: none", SavesGuard.Tree(Path.Combine(root, "nothing"), "bob", 100).EndsWith("(no saves folder)\r\n").ToString(), "True");

                // The bug report has the tree beside the settings.ini it sends.
                string ini = Path.Combine(root, @"data\7952987A\settings.ini");
                File.WriteAllText(ini, "[picture]\r\n");
                string zip = Path.Combine(root, "report.zip");
                BugReport.Write(zip, new List<KeyValuePair<string, string>> { new KeyValuePair<string, string>("settings.ini", ini) }, "Windows: test\r\n", 1 << 20, "bob", @"C:\Users\Bob");
                using (System.IO.Compression.ZipArchive z = new System.IO.Compression.ZipArchive(File.OpenRead(zip)))
                using (StreamReader r = new StreamReader(z.GetEntry("saves-tree.txt").Open()))
                    Same("saves guard: in the bug report", r.ReadToEnd(), tree);
            }
            finally { Directory.Delete(root, true); }
        }
    }
}
