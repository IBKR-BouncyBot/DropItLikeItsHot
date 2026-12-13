// The themes (1.4): Dark with orange is the look before them, colour for colour; every preset and accent keeps body text
// at 4.5:1 or more (WCAG 2's contrast ratio, computed here); the Theme and Accent colour rows give larp settings.ini's
// ui_theme / ui_accent and LARP_THEME / LARP_ACCENT with the names larp takes (larp-game settings.rs, larp-gpu
// overlay\theme.rs), and nothing for the defaults.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Text.RegularExpressions;

namespace Larp
{
    static partial class LauncherTests
    {
        // WCAG 2's relative luminance and contrast ratio (1 to 21).
        static double Luminance(Color c)
        {
            Func<int, double> lin = v => { double x = v / 255.0; return x <= 0.04045 ? x / 12.92 : Math.Pow((x + 0.055) / 1.055, 2.4); };
            return 0.2126 * lin(c.R) + 0.7152 * lin(c.G) + 0.0722 * lin(c.B);
        }

        static double Ratio(Color a, Color b)
        {
            double la = Luminance(a), lb = Luminance(b);
            return (Math.Max(la, lb) + 0.05) / (Math.Min(la, lb) + 0.05);
        }

        static string Rgb(Color c) { return c.R + "," + c.G + "," + c.B; }

        static void ThemeTests(Opt[] opts, string repo)
        {
            // Invariant: a PC with a decimal comma printed "21,00 4,54" and failed.
            Same("theme: the WCAG ratio", Ratio(Color.Black, Color.White).ToString("0.00", System.Globalization.CultureInfo.InvariantCulture) + " "
                + Ratio(Color.FromArgb(0x76, 0x76, 0x76), Color.White).ToString("0.00", System.Globalization.CultureInfo.InvariantCulture), "21.00 4.54");

            // Dark with orange: the colours of 1.4's launcher before themes, but Faint (106,106,110 then) and the new Edge
            // (the 1.4 layout pass's contrast fixes).
            Theme.Colours("dark", "orange", false);
            Same("theme: dark is the look before themes",
                string.Join(" ", new string[] { Rgb(Theme.Back), Rgb(Theme.Base), Rgb(Theme.Surface), Rgb(Theme.Panel), Rgb(Theme.Deep), Rgb(Theme.Raised), Rgb(Theme.Border),
                    Rgb(Theme.BorderHot), Rgb(Theme.Line), Rgb(Theme.Text), Rgb(Theme.Dim), Rgb(Theme.Faint), Rgb(Theme.Accent), Rgb(Theme.OnAccent),
                    Rgb(Theme.PickedTop), Rgb(Theme.PickedBottom), Rgb(Theme.PickedEdge), Rgb(Theme.Good), Rgb(Theme.Warn), Rgb(Theme.Bad), Rgb(Theme.Lift) })
                + " " + Theme.HighContrast + " " + Theme.Light,
                "14,14,15 18,18,19 24,24,25 18,18,19 10,10,11 36,36,38 40,40,42 72,72,75 31,31,33 236,236,237 160,160,163 147,147,151 244,138,46 28,17,6 44,44,46 32,32,34 56,56,59 96,200,128 236,196,72 240,96,88 255,255,255 False False");
            Same("theme: dark's control outline", Rgb(Theme.Edge), "110,110,113");

            // Every preset and accent: text and hints (Text, Dim) on every ground they are drawn on, the OK / Warning / Problem
            // colours on the page and the cards, the text on the accent (Play), and the accent itself on the page (the focus
            // ring, the bar under the page shown: 3:1, WCAG's for such marks). Faint (figures, tags in lists, disabled text)
            // 4.5:1 on every ground too, and the outline of controls (Edge) 3:1 on the page, the cards and the fields (1.4
            // layout pass; Faint was 2.6:1 and the outlines Border's 1.2:1 in Dark).
            foreach (string preset in Theme.Presets)
                foreach (string accent in Theme.Accents)
                {
                    Theme.Colours(preset, accent, false);
                    double worstText = 99, worstDim = 99, worstSignal = 99, worstFaint = 99, worstEdge = 99;
                    foreach (Color ground in new Color[] { Theme.Back, Theme.Base, Theme.Surface, Theme.Panel, Theme.Deep, Theme.Raised, Theme.PickedTop, Theme.PickedBottom })
                    {
                        worstText = Math.Min(worstText, Ratio(Theme.Text, ground));
                        worstDim = Math.Min(worstDim, Ratio(Theme.Dim, ground));
                        worstFaint = Math.Min(worstFaint, Ratio(Theme.Faint, ground));
                    }
                    foreach (Color ground in new Color[] { Theme.Back, Theme.Base, Theme.Surface, Theme.Panel, Theme.Raised })
                        worstEdge = Math.Min(worstEdge, Ratio(Theme.Edge, ground));
                    foreach (Color ground in new Color[] { Theme.Base, Theme.Surface })
                        foreach (Color signal in new Color[] { Theme.Good, Theme.Warn, Theme.Bad })
                            worstSignal = Math.Min(worstSignal, Ratio(signal, ground));
                    double onAccent = Ratio(Theme.OnAccent, Theme.Accent), accentOnPage = Math.Min(Ratio(Theme.Accent, Theme.Base), Ratio(Theme.Accent, Theme.Surface));
                    string name = "theme " + preset + " " + accent;
                    Console.WriteLine(string.Format(System.Globalization.CultureInfo.InvariantCulture, "{0,-24} text {1:0.00}  dim {2:0.00}  ok/warn/problem {3:0.00}  on accent {4:0.00}  accent {5:0.00}  faint {6:0.00}  outline {7:0.00}",
                        name + ":", worstText, worstDim, worstSignal, onAccent, accentOnPage, worstFaint, worstEdge));
                    Same(name + ": figures and tags (Faint) 4.5:1", (worstFaint >= 4.5).ToString(), "True");
                    Same(name + ": control outlines 3:1", (worstEdge >= 3).ToString(), "True");
                    Same(name + ": body text 4.5:1", (worstText >= 4.5 && worstDim >= 4.5).ToString(), "True");
                    Same(name + ": OK, Warning, Problem 4.5:1", (worstSignal >= 4.5).ToString(), "True");
                    Same(name + ": Play's text 4.5:1", (onAccent >= 4.5).ToString(), "True");
                    Same(name + ": the accent 3:1 on the page", (accentOnPage >= 3).ToString(), "True");
                }
            // High contrast is black, white and yellow whatever the accent; OLED's page is pure black; Light is light.
            Theme.Colours("contrast", "blue", false);
            Same("theme: high contrast", Rgb(Theme.Base) + " " + Rgb(Theme.Text) + " " + Rgb(Theme.Accent) + " " + Theme.HighContrast + " " + Theme.WindowsContrast, "0,0,0 255,255,255 255,224,0 True False");
            Theme.Colours("oled", "orange", false);
            Same("theme: OLED black", Rgb(Theme.Back) + " " + Rgb(Theme.Base) + " " + Rgb(Theme.Panel) + " " + Rgb(Theme.Accent), "0,0,0 0,0,0 0,0,0 244,138,46");
            Theme.Colours("light", "orange", false);
            Same("theme: light", (Luminance(Theme.Base) > 0.8 && Luminance(Theme.Text) < 0.02).ToString() + " " + Theme.Light + " " + Rgb(Theme.Lift) + " " + Rgb(Theme.OnAccent), "True True 0,0,0 255,255,255");
            // Windows' High Contrast on: its colours, whatever the theme (the launcher follows it).
            Theme.Colours("light", "pink", true);
            Same("theme: Windows' High Contrast wins", (Theme.Text == System.Drawing.SystemColors.WindowText && Theme.Accent == System.Drawing.SystemColors.Highlight).ToString() + " " + Theme.HighContrast + " " + Theme.Light, "True True False");
            // Unknown names: Dark and orange.
            Theme.Use("sepia", "teal");
            Same("theme: unknown names", Theme.Preset + " " + Theme.AccentName, "dark orange");
            Theme.Load();

            // The rows: launcher.ini's theme= and accent=, the default the look before themes, the names as larp's.
            Opt theme = Array.Find(opts, o => o.Key == "theme"), accentRow = Array.Find(opts, o => o.Key == "accent");
            Same("theme: rows", theme.Group + " " + theme.Otherwise + " " + string.Join("/", theme.Values) + " " + theme.Ini + " " + theme.Env
                + " | " + accentRow.Group + " " + accentRow.Otherwise + " " + string.Join("/", accentRow.Values) + " " + accentRow.Ini + " " + accentRow.Env,
                "Advanced dark dark/light/contrast/oled ui_theme LARP_THEME | Advanced orange orange/blue/green/purple/red/pink ui_accent LARP_ACCENT");
            Same("theme: the launcher's lists are the rows'", (string.Join("/", theme.Values) == string.Join("/", Theme.Presets) && string.Join("/", accentRow.Values) == string.Join("/", Theme.Accents)).ToString(), "True");
            Same("theme: the help says what it is for", (theme.Hint.StartsWith("Appearance of the launcher and larp's in-game menus") && accentRow.Hint.StartsWith("Appearance of the launcher and larp's in-game menus")).ToString(), "True");
            string rs = File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs"));
            Func<string, string> larps = key =>
            {
                List<string> texts = new List<string>();
                foreach (Match m in Regex.Matches(Regex.Match(rs, "key: \"" + key + "\",.*?when:", RegexOptions.Singleline).Value, "c\\(\"([^\"]*)\""))
                    texts.Add(m.Groups[1].Value);
                return string.Join("/", texts.ToArray());
            };
            Same("theme: larp's ui_theme and ui_accent", larps("ui_theme") + " " + larps("ui_accent"), string.Join("/", Theme.Presets) + " " + string.Join("/", Theme.Accents));
            // Nothing given for the defaults; the picked ones as larp reads them.
            Same("theme: no variable by default", (Env(new Store(), opts).Contains("LARP_THEME") || Env(new Store(), opts).Contains("LARP_ACCENT")).ToString(), "False");
            string picked = Env(Stored("theme", "light", "accent", "blue"), opts);
            Same("theme: picked", (picked.Contains("LARP_THEME=light") && picked.Contains("LARP_ACCENT=blue")).ToString(), "True");
            // settings.ini gets both (F10 shows the same), and reads back what F10 changed.
            string ini = Path.Combine(Temp("theme"), "settings.ini");
            Settings.Push(Stored("theme", "oled", "accent", "green"), opts, ini);
            string written = File.ReadAllText(ini);
            Same("theme: settings.ini", (Regex.IsMatch(written, @"ui_theme\s*=\s*oled") && Regex.IsMatch(written, @"ui_accent\s*=\s*green")).ToString(), "True");
            File.WriteAllText(ini, written.Replace("oled", "contrast"));
            Store back = Stored("synced", "1");
            Settings.Pull(back, opts, ini);
            Same("theme: F10's change comes back", back.Get("theme", "") + " " + back.Get("accent", ""), "contrast green");
            // At the defaults (Dark, orange) settings.ini gets no theme lines, and a picked one is taken out again.
            Settings.Push(Stored("theme", "dark", "accent", "orange"), opts, ini);
            written = File.ReadAllText(ini);
            Same("theme: defaults written as nothing", (written.Contains("ui_theme") || written.Contains("ui_accent")).ToString(), "False");
            string fresh = Path.Combine(Temp("theme-new"), "settings.ini");
            Settings.Push(new Store(), opts, fresh);
            Same("theme: a new settings.ini has no theme lines", (File.ReadAllText(fresh).Contains("ui_theme") || File.ReadAllText(fresh).Contains("ui_accent")).ToString(), "False");
            // F10's default (Y), or no line at all, comes back as the default.
            File.WriteAllText(ini, "[picture]\nui_theme = default\n");
            Store reset = Stored("synced", "1", "theme", "light", "accent", "blue");
            Settings.Pull(reset, opts, ini);
            Same("theme: F10's default comes back", Settings.Value(reset, opts, "theme") + " " + Settings.Value(reset, opts, "accent"), "dark orange");
            // The accent does nothing with High contrast (yellow): greyed out with why.
            Func<string, Store, string> why = (key, st) => HelpText.Why(Array.Find(opts, o => o.Key == key), st) ?? "(active)";
            Same("theme: accent greyed with High contrast", why("accent", Stored("theme", "contrast")).StartsWith("the Theme is High contrast") + " " + why("accent", new Store()), "True (active)");
        }
    }
}
