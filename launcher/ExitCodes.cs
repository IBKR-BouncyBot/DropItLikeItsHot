// After a run that ends in an error (1.4): the Play page shows the exit code, what it means and what to try, beside
// Save a bug report. The meanings are Windows' and DirectX's codes as larp's players met them (ISSUES.md).
using System;
using System.IO;

namespace Larp
{
    static class ExitCodes
    {
        public class Meaning { public string Code, What, Try; }

        // The code as players quote it: decimal for small ones, else 0x and eight hex digits too.
        public static string Show(int code)
        {
            return code >= -255 && code <= 255 ? code.ToString() : code + " (0x" + ((uint)code).ToString("X8") + ")";
        }

        // What exit code `code` means and what to try; `error`: larp's last "Error: " line ("" none).
        public static Meaning Explain(int code, string error)
        {
            Meaning m = new Meaning { Code = Show(code) };
            error = error ?? "";
            const string report = " If it happens again, Save a bug report and attach it to an issue.";
            if (error.IndexOf("memory allocation", StringComparison.OrdinalIgnoreCase) >= 0)
            {
                m.What = "Windows refused larp more memory: RAM and the page file were full.";
                m.Try = "Close other programs (browsers too); check System > Check this PC (page file, free disk)." + report;
                return m;
            }
            switch ((uint)code)
            {
                case 1:
                    m.What = error.Length > 0 ? "larp stopped: " + error : "larp stopped with an error (the log's last lines say which).";
                    m.Try = "Read the error; the Console tab shows the log." + report;
                    break;
                case 0x887A0005:
                case 0x887A0006:
                case 0x887A0007:
                    m.What = "The graphics card was reset (device removed, hung or reset): the driver stopped the game.";
                    m.Try = "Set the NVIDIA shader heap (System), update the graphics driver, and turn frame generation off. On a card with 8 GB or less, Texture detail 2 levels down." + report;
                    break;
                case 0x80000003:
                    m.What = "Something in the game's process hit a debug break (most often NVIDIA Streamline's frame generation).";
                    m.Try = "Turn frame generation off (Settings > Frame generation) and see if it stops." + report;
                    break;
                case 0xC0000005:
                    m.What = "The game read or wrote memory it should not (an access violation): a crash.";
                    m.Try = "Start again. Turn Developer mode off and take out Further switches you added." + report;
                    break;
                case 0xC0000409:
                    m.What = "A part of the game stopped itself on a fatal error (often memory that ran out).";
                    m.Try = "Close other programs; check System > Check this PC (page file, free disk)." + report;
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
    }
}
