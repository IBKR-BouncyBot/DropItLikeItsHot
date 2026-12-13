// Work from a background thread for the window's thread (1.4 test, owner 12-12): BeginInvoke throws while the window
// has no handle yet, and the start's System checks (fast since they read at once) came back before it had one, so their
// results were dropped and the System tab stayed on "Checking…". What comes before the handle waits here and is
// posted when the handle is made (Flush, from OnHandleCreated); what comes after a window was closed is dropped.
using System;
using System.Collections.Generic;
using System.Windows.Forms;

namespace Larp
{
    class UiQueue
    {
        readonly Control owner;
        readonly List<MethodInvoker> early = new List<MethodInvoker>();
        bool open;   // the handle is made and Flush ran: post at once

        public UiQueue(Control owner) { this.owner = owner; }

        // `a` run on the window's thread: now (posted) when it has a handle, else once it has one.
        public void Post(MethodInvoker a)
        {
            lock (early)
            {
                if (!open) { early.Add(a); return; }
            }
            try { if (!owner.IsDisposed) owner.BeginInvoke(a); }
            catch (InvalidOperationException) { }   // closed meanwhile
        }

        // The handle is there: what waited is posted, in order; from now on Post posts at once.
        public void Flush()
        {
            lock (early)
            {
                open = true;
                foreach (MethodInvoker a in early)
                    try { owner.BeginInvoke(a); } catch (InvalidOperationException) { }
                early.Clear();
            }
        }

        public int Waiting { get { lock (early) return early.Count; } }
    }
}
