// Screen readers (1.4, from Nipeno's launcher 1.3.4, which named 24 controls): the launcher's own painted controls say
// what they are and the value they show; every button, row, field and list has a name, the text beside it on screen.
// Nothing here changes what the window looks like.
using System;
using System.Windows.Forms;

namespace Larp
{
    // What a painted control tells a screen reader: its role and the value it shows now (null: the control's own).
    class Spoken : Control.ControlAccessibleObject
    {
        readonly AccessibleRole role;
        readonly Func<string> value;

        public Spoken(Control owner, AccessibleRole role, Func<string> value) : base(owner) { this.role = role; this.value = value; }

        public override AccessibleRole Role { get { return role; } }
        public override string Value { get { return value != null ? value() : base.Value; } set { } }
    }

    static class Speak
    {
        // A help text's first sentence (or line), for a description a screen reader reads after the name; null: none.
        public static string First(string about)
        {
            if (string.IsNullOrEmpty(about)) return null;
            string s = about.Split('\n')[0].Trim();
            int end = s.IndexOf(". ", StringComparison.Ordinal);
            return end > 0 ? s.Substring(0, end + 1) : s;
        }

        // `c` named `name` (its description `about`'s first sentence); `c` again.
        public static T Name<T>(T c, string name, string about) where T : Control
        {
            c.AccessibleName = name;
            if (about != null) c.AccessibleDescription = First(about);
            return c;
        }
    }
}
