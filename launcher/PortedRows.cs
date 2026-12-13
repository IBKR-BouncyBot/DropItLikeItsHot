// Rows ported from skuza-oss/vodka 0.5.5 (1.4; CREDITS.md), in a file of their own so the option list (Settings.Options
// in Launcher.cs) gains one line for them. Each row follows the list's rules: its group says where it shows, Ini or Env
// where larp reads it (launcher\tests check both against larp's source).
using System.Collections.Generic;

namespace Larp
{
    static class PortedRows
    {
        // Whether the launcher goes to the taskbar while the game runs (Shell.Watch): Advanced > Launcher while playing.
        public static bool Minimizes(Store s, Opt[] opts) { return Settings.Value(s, opts, "minimize") != "off"; }

        // Appended to the option list, after its own rows. `f10`: the line that says a row is in F10 too.
        public static void Add(List<Opt> list, string f10)
        {
            // Windows' language by default, as before (vodka #231, after megumiss's PR #137 there). settings.ini's
            // game_language (larp-game settings.rs), so F10's Display page has it too.
            list.Add(new Opt(Group.Game, "game_language", "Game language", "auto",
                new string[] { "auto", "en-US", "fr-FR", "de-DE", "it-IT", "es-ES", "es-MX", "pt-BR", "pt-PT", "ru-RU", "pl-PL", "ko-KR", "zh-CN", "zh-TW" },
                new string[] { "Windows' language", "English (US)", "French", "German", "Italian", "Spanish (Spain)", "Spanish (Mexico)",
                    "Portuguese (Brazil)", "Portuguese (Portugal)", "Russian", "Polish", "Korean", "Chinese (Simplified)", "Chinese (Traditional)" },
                "The language of the game's text and subtitles. Windows' language (the default) is what the game picks by itself; another gives the game that language whatever Windows is set to. Taken at the next Play." + f10)
                { Ini = "game_language" });
            // On by default, as the launcher has done since 1.4's shell (vodka 0.5.5 has the same, on by default, with a
            // toggle): Off keeps the launcher's window as it is while the game runs.
            list.Add(new Opt(Group.Advanced, "minimize", "Launcher while playing", "on",
                new string[] { "on", "off" },
                new string[] { "Minimised", "Left open" },
                "Minimised (the default): the launcher goes to the taskbar once the game's window shows and comes back when the game ends. Left open: the launcher's window stays as it is while the game runs."));
            // Off by default (vodka #223 there): only the panel is left out; the pipelines are made and the game is held at
            // its menu as before.
            list.Add(new Opt(Group.Advanced, "pipeline_banner", "Pipeline progress", "shown",
                new string[] { "shown", "hidden" },
                new string[] { "Shown", "Hidden" },
                "The \"Compiling pipelines\" or \"Loading cached pipelines\" panel across the top of the picture while the game's pipelines are made at its menu and in play. Hidden leaves the panel out; the pipelines are made and the menu waits for them all the same.")
                { Env = "LARP_HIDE_PIPELINE_BANNER", Sets = new string[] { null, "1" } });
            // Asked once at the first start (owner 12-12; Updates.Unanswered): Off until the player says Yes. This is network
            // access: one anonymous request to GitHub's API a start. Off here, or LARP_LAUNCHER_NO_UPDATE_CHECK=1, asks
            // only when Check for updates (Play, under the banner's place) is pressed.
            list.Add(new Opt(Group.Game, Updates.CheckKey, "Check for updates at start", "off",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "Asked once, at the launcher's first start. On: once at every start the launcher asks GitHub's API for the public repository's latest release (one anonymous request: nothing about this PC is sent); a newer one shows a banner at the top of Play with Update & Restart and Later. Off: it never goes online by itself; it asks only when you press Check for updates on the Play tab. Nothing is installed without your click."));
        }
    }
}
