// Windows Developer Mode (Settings > System > For developers), which the D3D12 runtime needs before it lets the game
// switch the graphics driver's background shader work off (crates\larp-gpu\src\background.rs). Without it the driver
// keeps compiling shaders again on its "D3D Background" threads for minutes after pipelines load (found by
// cRxw21). The Game page shows a notice with a button while it is off;
// the button runs `larp windows-dev-mode` as administrator (the same way as Set NVIDIA shader heap's `larp nvprofile`).
// Not the launcher's own "Developer mode" box (LARP_DEV=1), which is something else.
using System;
using Microsoft.Win32;

namespace Larp
{
    static class WinDevMode
    {
        public const string Key = @"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock";
        public const string Value = "AllowDevelopmentWithoutDevLicense";

        // On (true), off (false: the value missing or 0), or unknown (null: the key could not be read).
        public static bool? On()
        {
            try
            {
                using (RegistryKey k = Registry.LocalMachine.OpenSubKey(Key))
                    return Read(k == null ? null : k.GetValue(Value));
            }
            catch (Exception) { return null; }
        }

        // The registry value read as Windows does: a DWORD other than 0 is on; missing or anything else, off.
        public static bool Read(object value)
        {
            return value is int && (int)value != 0;
        }

        // Whether the Game page shows the notice: only when the value says off (unknown: no notice, nothing to offer).
        public static bool Notice(bool? on) { return on == false; }

        public const string Button = "Turn on (needs administrator)";
        public const string Title = "Windows Developer Mode is off";
        // The notice's line: what it costs, what the button does, how to undo it.
        public const string Text = "Without it the graphics driver keeps re-compiling shaders in the background for minutes while you play. The button turns it on so larp can switch that off; Windows Settings > System > For developers turns it off again.";
        public const string Help = "Windows Developer Mode lets larp switch off the graphics driver's background shader compiling, which otherwise runs for minutes after shaders load. The button sets the registry value Windows' own switch sets (HKLM\\" + Key + ", " + Value + " = 1); Windows asks for administrator rights once. Undo: Windows Settings > System > For developers > Developer Mode off. Until then larp runs those threads at idle priority (LARP_D3D_BG_IDLE).";

        // What `larp windows-dev-mode`'s exit code says (0 on, 1 failed, 2 needs administrator rights; -1 not run or
        // the rights refused, -2 no end within 60 s).
        public static string Said(int code)
        {
            if (code == 0) return "Windows Developer Mode is on: the game switches the driver's background shader work off from the next start.";
            if (code == -1 || code == 2) return "Windows Developer Mode left off (administrator rights not given).";
            if (code == -2) return "Windows Developer Mode: larp windows-dev-mode did not end within 60 s.";
            return "Windows Developer Mode could not be turned on (larp windows-dev-mode code " + code + "). Windows Settings > System > For developers turns it on by hand.";
        }

        // The bug report's line.
        public static string Word(bool? on) { return on == true ? "on" : on == false ? "off (the driver's background shader work cannot be switched off)" : "unknown"; }
    }
}
