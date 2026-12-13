// After a run that ends in an error (1.4; the crash advice from Nipeno's launcher 1.3.4, PR #2): the Play page shows
// the exit code, what it means and what to try, beside Save a bug report, Show me (the tab or Settings page named) and
// Dismiss. The meanings are Windows' and DirectX's codes as larp's players met them (ISSUES.md), larp's exit 1 and Rust's
// 101, read with the run's crash report in crashes.log (larp-loader crash.rs: "unix time <s>, process <id>", then the
// text) and larp's last "Error: " line.
using System;
using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;

namespace Larp
{
    static class ExitCodes
    {
        // Tab: the tab Show me opens ("System", "Settings"; null: none); Page: the Settings page there.
        public class Meaning { public string Code, What, Try, Tab, Page; }

        // The code as players quote it: decimal for small ones, else 0x and eight hex digits too.
        public static string Show(int code)
        {
            return code >= -255 && code <= 255 ? code.ToString() : code + " (0x" + ((uint)code).ToString("X8") + ")";
        }

        public static Meaning Explain(int code, string error) { return Explain(code, error, "", false); }

        // What exit code `code` means and what to try; `error`: larp's last "Error: " line ("" none); `crash`: the
        // run's part of crashes.log ("" none); `heapUnset`: an NVIDIA card whose shader heap is not set.
        public static Meaning Explain(int code, string error, string crash, bool heapUnset)
        {
            Meaning m = new Meaning { Code = Show(code) };
            error = error ?? "";
            crash = crash ?? "";
            string both = crash + "\n" + error;
            uint u = (uint)code;
            const string report = " If it happens again, Save a bug report and attach it to an issue.";
            if (u == 0x887A0005 || u == 0x887A0006 || u == 0x887A0007 || u == 0x887A0020
                || Regex.IsMatch(both, @"host GPU failure|device removed|DEVICE_REMOVED|DEVICE_HUNG|DXGI_ERROR_DEVICE", RegexOptions.IgnoreCase))
            {
                m.What = "The graphics card was reset (device removed, hung or reset): the driver stopped the game.";
                if (heapUnset)
                {
                    m.Try = "The NVIDIA shader heap is still at the driver's 512 MB, which is known to cause this: set it on the System tab (NVIDIA shader heap), then play again." + report;
                    m.Tab = "System";
                }
                else
                {
                    m.Try = "Update the graphics driver and turn frame generation off (Settings > Upscaling & Frame generation). On a card with 8 GB or less, Settings > Graphics > Texture detail 2 levels down." + report;
                    m.Tab = "Settings"; m.Page = "Graphics";
                }
                return m;
            }
            if (u == 0xC0000017 || u == 0x8007000E || u == 1455 || u == 0x800705AF
                || Regex.IsMatch(both, @"memory allocation|os error 1455|paging file is too small|commit limit|out of memory|E_OUTOFMEMORY|0x8007000E", RegexOptions.IgnoreCase))
            {
                m.What = "Windows refused larp more memory: RAM and the page file were full.";
                m.Try = "Close other programs (browsers too). On the System tab, Page file and Free disk say whether the page file is too small or its drive full (Let Windows manage fixes the page file)." + report;
                m.Tab = "System";
                return m;
            }
            if (u == 0xC0000135 || u == 0xC0000142 || u == 0xC000007B || Regex.IsMatch(error, @"os error 126\b|os error 193\b"))
            {
                m.What = "A program file beside larp.exe did not load (a DLL missing, damaged or of another kind).";
                m.Try = "Unpack the release again into an empty folder, then bring your own keys over with Settings > Game & Folders > Bring over from an older version… (your saves and settings are in this folder's data\\: unpack into a new folder, never over the old one, and bring them over the same way)." + report;
                m.Tab = "Settings"; m.Page = "Game & Folders";
                return m;
            }
            if (u == 101 || Regex.IsMatch(crash, @"^larp: panic", RegexOptions.Multiline))
            {
                m.What = "larp stopped on an error of its own (a panic): a bug in larp, not a setting.";
                m.Try = "Save a bug report and attach it to an issue, with what you were doing; it has the log and the crash report.";
                return m;
            }
            switch (u)
            {
                case 1:
                    m.What = error.Length > 0 ? "larp stopped: " + error : "larp stopped with an error (the log's last lines say which).";
                    m.Try = "Read the error; Show the log opens it on the Console tab." + report;
                    break;
                case 0x80000003:
                    m.What = "Something in the game's process hit a debug break (most often NVIDIA Streamline's frame generation).";
                    m.Try = "Turn frame generation off (Settings > Upscaling & Frame generation) and see if it stops." + report;
                    m.Tab = "Settings"; m.Page = "Upscaling & Frame generation";
                    break;
                case 0xC0000005:
                    m.What = "The game read or wrote memory it should not (an access violation): a crash.";
                    m.Try = "Start again. Turn Developer mode off and take out Further switches you added." + report;
                    break;
                case 0xC0000409:
                    m.What = "A part of the game stopped itself on a fatal error (often memory that ran out).";
                    m.Try = "Close other programs; on the System tab, Page file and Free disk say whether memory or room is short." + report;
                    m.Tab = "System";
                    break;
                case 0xC00000FD:
                    m.What = "The game ran out of stack (a stack overflow).";
                    m.Try = "Start again." + report;
                    break;
                case 0xC0000374:
                    m.What = "The game's memory was damaged (heap corruption).";
                    m.Try = "Start again; take out Further switches you added." + report;
                    break;
                case 0xC000001D:
                    m.What = "The processor met an instruction it does not have.";
                    m.Try = "Set Settings > Advanced > CPU build to Standard and play again; if it still happens, save a bug report: it says which processor this is.";
                    m.Tab = "Settings"; m.Page = "Advanced";
                    break;
                case 0xC000013A:
                    m.What = "The game was closed from outside (its console closed, or Ctrl+C).";
                    m.Try = "Nothing to do if you closed it.";
                    break;
                default:
                    m.What = error.Length > 0 ? "larp ended: " + error : "larp ended with an error code it does not explain.";
                    m.Try = "Save a bug report and attach it to an issue.";
                    break;
            }
            return m;
        }

        // The Show me button's words for `m` (null: no button).
        public static string ShowMe(Meaning m)
        {
            return m.Tab == null ? null : m.Page != null ? "Open " + m.Page : "Open " + m.Tab;
        }

        // The last "Error: ..." line of the log at `path` ("" if none); read shared, as the game may still write it.
        public static string LastError(string path)
        {
            try
            {
                string found = "";
                using (FileStream f = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader r = new StreamReader(f))
                {
                    string line;
                    while ((line = r.ReadLine()) != null)
                        if (line.StartsWith("Error: ", StringComparison.Ordinal)) found = line.Substring(7);
                }
                return found;
            }
            catch (Exception) { return ""; }
        }

        // The run's part of crashes.log text `log`: every report of process `pid` (0: any) written at or after `since`
        // (unix seconds, a minute's slack for the clock), "" for none. Only matched against, never shown.
        public static string CrashSince(string log, long since, int pid)
        {
            if (string.IsNullOrEmpty(log)) return "";
            MatchCollection heads = Regex.Matches(log, @"^unix time (\d+), process (\d+)\r?$", RegexOptions.Multiline);
            string found = "";
            for (int n = 0; n < heads.Count; n++)
            {
                long at;
                int id;
                if (!long.TryParse(heads[n].Groups[1].Value, NumberStyles.None, CultureInfo.InvariantCulture, out at) || at + 60 < since) continue;
                if (pid != 0 && int.TryParse(heads[n].Groups[2].Value, NumberStyles.None, CultureInfo.InvariantCulture, out id) && id != pid) continue;
                int start = heads[n].Index + heads[n].Length, end = n + 1 < heads.Count ? heads[n + 1].Index : log.Length;
                found += log.Substring(start, end - start).Trim() + "\n";
            }
            return found;
        }

        // crashes.log's part (CrashSince) for the run of process `pid` started at `started` (local time); "" when there is
        // none or the file cannot be read. Read shared, as larp may still append to it.
        public static string ReadCrash(string file, DateTime started, int pid)
        {
            try
            {
                if (file == null || !File.Exists(file)) return "";
                string text;
                using (FileStream f = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader r = new StreamReader(f)) text = r.ReadToEnd();
                long since = (long)(started.ToUniversalTime() - new DateTime(1970, 1, 1, 0, 0, 0, DateTimeKind.Utc)).TotalSeconds;
                return CrashSince(text, since, pid);
            }
            catch (Exception) { return ""; }
        }
    }
}
