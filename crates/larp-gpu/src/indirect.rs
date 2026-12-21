//! Indirect execution's arguments, bounded before the GPU reads them. The
//! title's own compute passes write most of them; a pass we drop or
//! translate wrongly leaves whatever the memory held, and a draw of four
//! billion vertices or a dispatch past the host's limits runs until the
//! host resets the display driver. So active records are copied and clamped
//! on the GPU into a device-local scratch buffer, just before execution, by a
//! compute shader of ours (HLSL compiled by the system's compiler; a 5.1
//! shader with its root signature inside), leaving the title's argument and
//! count buffers untouched.
//!
//! Each clamp of a recording writes a place of the list's scratch buffer
//! of its own (`HostList::indirect_slot`), which stays in the common state
//! as the host copies do: what orders the record's write before the
//! clamp's read is the title's barrier to execute-indirect, widened to the
//! clamp's compute read (`crate::barriers` `Read::widen`), and the clamp's
//! write before the fetch one global barrier after it
//! (`crate::barriers::Wait::ClampAfter`). The budget's words are touched
//! by atomics only (in the source below), between clamps unordered. The
//! executions that read the scratch record no barrier of their own.
//!
//! When a count buffer is given, threads at or past `min(max, count)` return
//! immediately without charging the list's budget or reading uninitialized
//! tail slots. Each list has a budget (2^27 vertex instances or threads,
//! groups counted as 64 threads, mesh groups as 128): active records past it
//! run empty, saturating without 32-bit wraparound so a list of thousands of
//! garbage records cannot run for seconds either.
//!
//! A draw record of 2^23 or more vertices or indices an instance, and a
//! mesh record over 65,535 groups, is a slot the title has not filled (it
//! leaves all ones there): such a record runs empty and charges nothing.
//!
//! shortcut: the bounds (below 2^23 vertices an instance, 2^26 vertex
//! instances, 65,535 groups per dimension and 2^20 per dispatch,
//! one-dimensional mesh dispatches, the budget) cut legitimate work beyond them; raise them if
//! the title needs more.

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{HostList, host};

// Written for both compilers `D3DCompile` may be: Microsoft's and, under
// Wine, vkd3d-shader's, which lacks `ByteAddressBuffer`/`RWByteAddressBuffer`
// methods, `[allow_uav_condition]`, and embedded `[RootSignature(...)]`.
// Root SRVs/UAVs take structured word buffers identically.
const SOURCE: &str = r#"
cbuffer Record : register(b0) {
    uint kind;
    uint stride;
    uint records;
    uint args_offset;
    // Bit 0: a count buffer bounds the records. Bit 2: one dispatch,
    // written as SPLIT records of at most 65,535 groups in x each. Bit 3:
    // the check below.
    uint has_count;
    // (In the check: the program's tag.)
    uint count_offset;
};
StructuredBuffer<uint> src_args : register(t0);
StructuredBuffer<uint> count_buf : register(t1);
RWStructuredBuffer<uint> dst_args : register(u0);
// The list's work so far (vertex instances, threads): past the budget,
// records run empty.
RWStructuredBuffer<uint> budget : register(u1);
static const uint BUDGET = 1u << 27;
// The vertices or indices an instance from which a draw record runs empty.
static const uint MOST_DRAW = 1u << 23;
// Groups of one dispatch; more run empty.
static const uint GROUPS = 1u << 20;
#ifdef NATIVE_SPLIT
static const uint SPLIT = NATIVE_SPLIT;
#else
static const uint SPLIT = 4;
#endif
// Each group charges the budget once: the costs of its records go here,
// one thread charges their sum, saturating as each record would in lane
// order, and every thread then reads whether its own record fitted. A
// compare and swap per record, 64 threads racing for one word, cost a
// round for each record, and in memory the CPU maps (where the
// budget was) every atomic crosses the bus on a card of its own.
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint eff_count = records;
    // Bit 3: the check of one dispatch record executed as made (one group,
    // diagnostics): budget word 7 counts a record that asks more than
    // 65,535 groups in a dimension, word 8 takes the largest x, word 9 the
    // tag of a program whose record did. No record is active then: nothing
    // else is charged or written.
    if ((has_count & 8u) != 0) {
        if (id.x == 0) {
            uint at = args_offset / 4u;
            uint3 given = uint3(src_args[at], src_args[at + 1u], src_args[at + 2u]);
            uint was;
            if (max(given.x, max(given.y, given.z)) > 65535u) {
                InterlockedAdd(budget[7], 1u, was);
                InterlockedMax(budget[9], count_offset, was);
            }
            InterlockedMax(budget[8], given.x, was);
        }
        eff_count = 0;
    }
    bool split = (has_count & 4u) != 0;
    if ((has_count & 1u) != 0) {
        eff_count = min(eff_count, count_buf[count_offset / 4u]);
    }
    // Threads past the records take part in the group's charge (cost 0)
    // and store nothing.
    bool active = id.x < eff_count;
    uint stride_words = stride / 4u;
    uint src_at = (args_offset / 4u) + id.x * stride_words;
    uint dst_at = id.x * stride_words;
    uint rkind = kind;
    uint cost = 0;
    uint asked = 0;
    uint2 draw_counts = uint2(0, 0);
    uint3 groups = uint3(0, 0, 0);
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    if (active && rkind <= 1) {
        // Draws: vertex or index count, then instances.
        uint2 want = uint2(src_args[src_at], src_args[src_at + 1u]);
        // A record of MOST_DRAW vertices or indices an instance, or more, is
        // no draw of the title's (a slot it has not filled): it runs empty
        // and charges nothing (a window checker found 90 records of 2^24
        // vertices in one list).
        if (want.x >= MOST_DRAW) {
            want = uint2(0, 0);
        }
        uint count = want.x;
        uint instances = min(want.y, (1u << 26) / max(count, 1u));
        cost = count * instances;
        draw_counts = uint2(count, instances);
    } else if (active && rkind == 2) {
        uint3 given = uint3(src_args[src_at], src_args[src_at + 1u], src_args[src_at + 2u]);
        uint3 g = min(given, uint3(65535u, 65535u, 65535u));
        // In parts: one dimension, and not the garbage of an argument
        // nothing wrote.
#ifdef NATIVE_SPLIT
        if (split && g.y <= 1u && g.z <= 1u) {
            g = given.x <= GROUPS ? given : uint3(0, 0, 0);
        }
#else
        if (split && g.y <= 1u && g.z <= 1u && given.x <= SPLIT * 65535u) {
            g.x = given.x;
        }
#endif
        // x * y fits 32 bits; the whole count may not.
        if (g.z != 0 && g.x * g.y > GROUPS / g.z) {
            g = uint3(0, 0, 0);
        }
        cost = g.x * g.y * g.z * 64u;
        groups = g;
    } else if (active) {
        // Mesh dispatches: the console's are one-dimensional.
        uint3 g = uint3(src_args[src_at], src_args[src_at + 1u], src_args[src_at + 2u]);
        // A record over the most a dispatch runs is a slot the title has
        // not filled (all ones): empty, and not counted as asked either.
        // As 65,535 groups, its meshlets would read through the garbage
        // beside it, past every buffer.
        if (g.x > 65535u) {
            g = uint3(0, 0, 0);
        }
        asked = g.x;
        g = uint3(g.x, min(g.y, 1u), min(g.z, 1u));
        cost = g.x * g.y * g.z * 128u;
        groups = g;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && rkind > 2) {
        // Diagnostics, in the budget buffer's next words (below): the
        // largest group count a mesh record asked for, and the groups
        // asked in all.
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    // The group's own records: none for a group past a count buffer's
    // count (an execution may ask for thousands and count a few), which
    // touches the budget not at all, as its threads did not before.
    uint first = id.x - gi;
    uint n = eff_count > first ? min(64u, eff_count - first) : 0u;
    if (gi == 0 && n > 0) {
        // What the records charge, from `before` on, in lane order: a
        // record that does not fit whole runs empty and takes the rest.
        // Only the group's own records are walked.
        uint before;
        InterlockedOr(budget[0], 0, before);
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next <= c) ? BUDGET : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            InterlockedCompareExchange(budget[0], before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at <= c) ? BUDGET : (at + c);
            }
            fits[k] = fit;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0) {
        uint was;
        InterlockedMax(budget[1], largest_asked, was);
        InterlockedAdd(budget[2], all_asked, was);
    }
    if (!active) {
#ifdef NATIVE_SPLIT
        // A counted single dispatch can have no work. Clear all parts
        // without ever reading that inactive record or charging it.
        if (split && eff_count == 0u && id.x < SPLIT) {
            dst_args[id.x * 3u] = 0u;
            dst_args[id.x * 3u + 1u] = 0u;
            dst_args[id.x * 3u + 2u] = 0u;
        }
#endif
        return;
    }
    bool over = fits[gi] == 0;
    {
        // Diagnostics, budget words 5 and 6: the records whose counts
        // leave here other than the title wrote them (5), all (6).
        bool changed;
        if (rkind <= 1) {
            uint2 out2 = over ? uint2(0, 0) : draw_counts;
            changed = out2.x != src_args[src_at] || out2.y != src_args[src_at + 1u];
        } else {
            uint3 out3 = over ? uint3(0, 0, 0) : groups;
            changed = out3.x != src_args[src_at] || out3.y != src_args[src_at + 1u] || out3.z != src_args[src_at + 2u];
        }
        uint noted;
        InterlockedAdd(budget[6], 1u, noted);
        if (changed) {
            InterlockedAdd(budget[5], 1u, noted);
        }
    }
    if (rkind <= 1) {
        if (over) {
            draw_counts = uint2(0, 0);
        }
        dst_args[dst_at] = draw_counts.x;
        dst_args[dst_at + 1u] = draw_counts.y;
        for (uint off = 2u; off < stride_words; off += 1u) {
            dst_args[dst_at + off] = src_args[src_at + off];
        }
    } else {
        if (over) {
            groups = uint3(0, 0, 0);
        }
        if (split) {
            for (uint part = 0; part < SPLIT; part++) {
                uint before = part * 65535u;
                uint x = groups.x > before ? min(groups.x - before, 65535u) : 0u;
                dst_args[dst_at + part * 3u] = x;
                dst_args[dst_at + part * 3u + 1u] = groups.y;
                dst_args[dst_at + part * 3u + 2u] = groups.z;
            }
            return;
        }
        dst_args[dst_at] = groups.x;
        dst_args[dst_at + 1u] = groups.y;
        dst_args[dst_at + 2u] = groups.z;
        for (uint off = 3u; off < stride_words; off += 1u) {
            dst_args[dst_at + off] = src_args[src_at + off];
        }
    }
}
"#;

/// [`SOURCE`] with `LARP_INDIRECT_CLAMP_FAST=1` (eyyun, larpcity/larp #1477, by way of PR #272):
/// the group's costs summed once (saturated past the budget), and when the whole group fits, one
/// compare-and-swap charges it and every record runs as asked without the per-record walk; else
/// the same lane-order walk. The diagnostics words are counted per group in group-shared memory
/// (one global atomic a group, not one a thread), and a mesh record that asks for no groups is
/// not counted as asked (the "sticky saturation" fix). The same counts reach the card.
const SOURCE_FAST: &str = r#"
cbuffer Record : register(b0) {
    uint kind;
    uint stride;
    uint records;
    uint args_offset;
    // Bit 0: a count buffer bounds the records. Bit 2: one dispatch,
    // written as SPLIT records of at most 65,535 groups in x each. Bit 3:
    // the check below.
    uint has_count;
    // (In the check: the program's tag.)
    uint count_offset;
};
StructuredBuffer<uint> src_args : register(t0);
StructuredBuffer<uint> count_buf : register(t1);
RWStructuredBuffer<uint> dst_args : register(u0);
// The list's work so far (vertex instances, threads): past the budget,
// records run empty.
RWStructuredBuffer<uint> budget : register(u1);
static const uint BUDGET = 1u << 27;
// The vertices or indices an instance from which a draw record runs empty.
static const uint MOST_DRAW = 1u << 23;
// Groups of one dispatch; more run empty.
static const uint GROUPS = 1u << 20;
#ifdef NATIVE_SPLIT
static const uint SPLIT = NATIVE_SPLIT;
#else
static const uint SPLIT = 4;
#endif
// Each group charges the budget once: the costs of its records go here,
// one thread charges their sum, saturating as each record would in lane
// order, and every thread then reads whether its own record fitted. A
// compare and swap per record, 64 threads racing for one word, cost a
// round for each record, and in memory the CPU maps (where the
// budget was) every atomic crosses the bus on a card of its own.
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint group_all_fit;
groupshared uint largest_asked;
groupshared uint all_asked;
groupshared uint changed_count;
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint eff_count = records;
    // Bit 3: the check of one dispatch record executed as made (one group,
    // diagnostics): budget word 7 counts a record that asks more than
    // 65,535 groups in a dimension, word 8 takes the largest x, word 9 the
    // tag of a program whose record did. No record is active then: nothing
    // else is charged or written.
    if ((has_count & 8u) != 0) {
        if (id.x == 0) {
            uint at = args_offset / 4u;
            uint3 given = uint3(src_args[at], src_args[at + 1u], src_args[at + 2u]);
            uint was;
            if (max(given.x, max(given.y, given.z)) > 65535u) {
                InterlockedAdd(budget[7], 1u, was);
                InterlockedMax(budget[9], count_offset, was);
            }
            InterlockedMax(budget[8], given.x, was);
        }
        eff_count = 0;
    }
    bool split = (has_count & 4u) != 0;
    if ((has_count & 1u) != 0) {
        eff_count = min(eff_count, count_buf[count_offset / 4u]);
    }
    // Threads past the records take part in the group's charge (cost 0)
    // and store nothing.
    bool active = id.x < eff_count;
    uint stride_words = stride / 4u;
    uint src_at = (args_offset / 4u) + id.x * stride_words;
    uint dst_at = id.x * stride_words;
    uint rkind = kind;
    uint cost = 0;
    uint asked = 0;
    uint2 draw_counts = uint2(0, 0);
    uint3 groups = uint3(0, 0, 0);
    uint3 orig = uint3(0, 0, 0);
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
        changed_count = 0;
        group_all_fit = 0;
    }
    if (active && rkind <= 1) {
        // Draws: vertex or index count, then instances.
        uint2 want = uint2(src_args[src_at], src_args[src_at + 1u]);
        orig = uint3(want.x, want.y, 0u);
        // A record of MOST_DRAW vertices or indices an instance, or more, is
        // no draw of the title's (a slot it has not filled): it runs empty
        // and charges nothing (a window checker found 90 records of 2^24
        // vertices in one list).
        if (want.x >= MOST_DRAW) {
            want = uint2(0, 0);
        }
        uint count = want.x;
        uint instances = min(want.y, (1u << 26) / max(count, 1u));
        cost = count * instances;
        draw_counts = uint2(count, instances);
    } else if (active && rkind == 2) {
        uint3 given = uint3(src_args[src_at], src_args[src_at + 1u], src_args[src_at + 2u]);
        orig = given;
        uint3 g = min(given, uint3(65535u, 65535u, 65535u));
        // In parts: one dimension, and not the garbage of an argument
        // nothing wrote.
#ifdef NATIVE_SPLIT
        if (split && g.y <= 1u && g.z <= 1u) {
            g = given.x <= GROUPS ? given : uint3(0, 0, 0);
        }
#else
        if (split && g.y <= 1u && g.z <= 1u && given.x <= SPLIT * 65535u) {
            g.x = given.x;
        }
#endif
        // x * y fits 32 bits; the whole count may not.
        if (g.z != 0 && g.x * g.y > GROUPS / g.z) {
            g = uint3(0, 0, 0);
        }
        cost = g.x * g.y * g.z * 64u;
        groups = g;
    } else if (active) {
        // Mesh dispatches: the console's are one-dimensional.
        uint3 g = uint3(src_args[src_at], src_args[src_at + 1u], src_args[src_at + 2u]);
        orig = g;
        // A record over the most a dispatch runs is a slot the title has
        // not filled (all ones): empty, and not counted as asked either.
        // As 65,535 groups, its meshlets would read through the garbage
        // beside it, past every buffer.
        if (g.x > 65535u) {
            g = uint3(0, 0, 0);
        }
        asked = g.x;
        g = uint3(g.x, min(g.y, 1u), min(g.z, 1u));
        cost = g.x * g.y * g.z * 128u;
        groups = g;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && rkind > 2 && asked != 0) {
        // Diagnostics, in the budget buffer's next words (below): the
        // largest group count a mesh record asked for, and the groups
        // asked in all.
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    // The group's own records: none for a group past a count buffer's
    // count (an execution may ask for thousands and count a few), which
    // touches the budget not at all, as its threads did not before.
    uint first = id.x - gi;
    uint n = eff_count > first ? min(64u, eff_count - first) : 0u;
    if (gi == 0 && n > 0) {
        // Pre-sum the group's cost once (saturated at BUDGET + 1 to prevent
        // 32-bit wrap). When the whole group fits, the CAS retries in O(1)
        // and skips the per-record `fits[]` pass; otherwise we fall back to
        // the exact lane-order saturating walk (eyyun, larpcity #1477).
        uint total_cost = 0;
        for (uint j = 0; j < n; j++) {
            uint c = costs[j];
            if (c > BUDGET - total_cost) {
                total_cost = BUDGET + 1u;
                break;
            }
            total_cost += c;
        }
        if (total_cost == 0) {
            group_all_fit = 1u;
        } else {
            uint before;
            InterlockedOr(budget[0], 0, before);
            bool all_fit = false;
            while (before < BUDGET) {
                uint next;
                if (total_cost <= BUDGET - before) {
                    next = before + total_cost;
                    all_fit = true;
                } else {
                    all_fit = false;
                    next = before;
                    for (uint j = 0; j < n; j++) {
                        uint c = costs[j];
                        if (c > 0 && next < BUDGET) {
                            next = (BUDGET - next <= c) ? BUDGET : (next + c);
                        }
                    }
                }
                if (next == before) break;
                uint prev;
                InterlockedCompareExchange(budget[0], before, next, prev);
                if (prev == before) break;
                before = prev;
            }
            if (all_fit && before < BUDGET) {
                group_all_fit = 1u;
            } else {
                uint at = before;
                for (uint k = 0; k < n; k++) {
                    uint c = costs[k];
                    uint fit = 1;
                    if (c > 0) {
                        fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                        at = (at >= BUDGET || BUDGET - at <= c) ? BUDGET : (at + c);
                    }
                    fits[k] = fit;
                }
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    bool over = active && group_all_fit == 0u && fits[gi] == 0u;
    if (active) {
        // Diagnostics, budget words 5 and 6: aggregate changed records in
        // group-shared memory instead of issuing per-thread global atomics,
        // reusing the cached original words instead of re-reading src_args.
        bool changed;
        if (rkind <= 1) {
            uint2 out2 = over ? uint2(0, 0) : draw_counts;
            changed = out2.x != orig.x || out2.y != orig.y;
        } else {
            uint3 out3 = over ? uint3(0, 0, 0) : groups;
            changed = out3.x != orig.x || out3.y != orig.y || out3.z != orig.z;
        }
        if (changed) {
            uint was;
            InterlockedAdd(changed_count, 1u, was);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0) {
        uint was;
        if (rkind > 2 && all_asked != 0) {
            InterlockedMax(budget[1], largest_asked, was);
            InterlockedAdd(budget[2], all_asked, was);
        }
        InterlockedAdd(budget[6], n, was);
        if (changed_count != 0) {
            InterlockedAdd(budget[5], changed_count, was);
        }
    }
    if (!active) {
#ifdef NATIVE_SPLIT
        // A counted single dispatch can have no work. Clear all parts
        // without ever reading that inactive record or charging it.
        if (split && eff_count == 0u && id.x < SPLIT) {
            dst_args[id.x * 3u] = 0u;
            dst_args[id.x * 3u + 1u] = 0u;
            dst_args[id.x * 3u + 2u] = 0u;
        }
#endif
        return;
    }
    if (rkind <= 1) {
        if (over) {
            draw_counts = uint2(0, 0);
        }
        dst_args[dst_at] = draw_counts.x;
        dst_args[dst_at + 1u] = draw_counts.y;
        for (uint off = 2u; off < stride_words; off += 1u) {
            dst_args[dst_at + off] = src_args[src_at + off];
        }
    } else {
        if (over) {
            groups = uint3(0, 0, 0);
        }
        if (split) {
            for (uint part = 0; part < SPLIT; part++) {
                uint before = part * 65535u;
                uint x = groups.x > before ? min(groups.x - before, 65535u) : 0u;
                dst_args[dst_at + part * 3u] = x;
                dst_args[dst_at + part * 3u + 1u] = groups.y;
                dst_args[dst_at + part * 3u + 2u] = groups.z;
            }
            return;
        }
        dst_args[dst_at] = groups.x;
        dst_args[dst_at + 1u] = groups.y;
        dst_args[dst_at + 2u] = groups.z;
        for (uint off = 3u; off < stride_words; off += 1u) {
            dst_args[dst_at + off] = src_args[src_at + off];
        }
    }
}
"#;

struct Clamp {
    parts: u32,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Clamp {}
// SAFETY: as above.
unsafe impl Sync for Clamp {}

fn clamp() -> Option<&'static Clamp> {
    static CLAMP: std::sync::OnceLock<Option<Clamp>> = std::sync::OnceLock::new();
    CLAMP
        .get_or_init(|| match make() {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!(error = %e, "no argument clamp: indirect execution dropped");
                None
            }
        })
        .as_ref()
}

/// The clamp's pipeline: one of our own that any run can make, for what
/// the host says of itself in a pipeline's cached blob
/// (`crate::pipeline::blobs`).
pub(crate) fn own_pipeline() -> Option<&'static ID3D12PipelineState> {
    clamp().map(|c| &c.pso)
}

fn make() -> windows::core::Result<Clamp> {
    let device = &host().ok_or_else(windows::core::Error::empty)?.device;
    make_for(device)
}

fn make_for(device: &ID3D12Device) -> windows::core::Result<Clamp> {
    let source = if crate::perf_flags::indirect_clamp_fast() { SOURCE_FAST } else { SOURCE };
    make_from(device, source, native_5k())
}

/// Compile the shader and size its scratch slot from the same part count.
fn make_from(device: &ID3D12Device, source: &str, native: bool) -> windows::core::Result<Clamp> {
    let parts = capacity(native);
    let extended;
    let source = if native {
        extended = format!("#define NATIVE_SPLIT {parts}u\n{source}");
        extended.as_str()
    } else {
        source
    };
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("clamp"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            // SAFETY: the blob's own bytes.
            let text = unsafe {
                std::slice::from_raw_parts(
                    errors.GetBufferPointer().cast::<u8>(),
                    errors.GetBufferSize(),
                )
            };
            tracing::warn!("argument clamp: its shader did not compile: {}", String::from_utf8_lossy(text));
        }
        return Err(e);
    }
    let code = code.ok_or_else(windows::core::Error::empty)?;
    let root = root_signature(device)?;
    // SAFETY: the blob's own bytes.
    unsafe {
        let bytes =
            std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        })?;
        Ok(Clamp { parts, root, pso })
    }
}

/// Constants b0 (six words), SRVs t0..t1, and UAVs u0..u1.
fn root_signature(device: &ID3D12Device) -> windows::core::Result<ID3D12RootSignature> {
    crate::host::root_signature_from_params(
        device,
        &[
            crate::host::root_param_constants(0, 6),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        ],
    )
}

/// Minimum record byte stride for a supported PC indirect argument `kind`.
fn min_stride(kind: u32) -> Option<u32> {
    match kind {
        0 => Some(16),
        1 => Some(20),
        2 | 10 => Some(12),
        _ => None,
    }
}

/// Validates record alignment and returns the scratch byte size `stride * records`.
fn validate_layout(
    (kind, stride, records): (u32, u32, u32),
    src_offset: u64,
    count_offset: Option<u64>,
) -> Option<u64> {
    let min = min_stride(kind)?;
    if stride < min || !stride.is_multiple_of(4) || !src_offset.is_multiple_of(4) {
        return None;
    }
    if count_offset.is_some_and(|off| !off.is_multiple_of(4)) {
        return None;
    }
    let bytes = u64::from(stride).checked_mul(u64::from(records))?;
    (bytes <= u64::from(u32::MAX)).then_some(bytes)
}

/// The parts [`bound_split`] makes of a dispatch, the most groups of each,
/// and the bytes between them. Four parts hold the stock final gather:
/// 8 groups for each 16x16 tile are 153,920 at
/// 2960x1664 and 259,200 at 3840x2160, and a record over what the parts
/// hold runs its first 65,535 groups alone (the clamp), so the tiles after
/// them keep what they showed before.
pub(crate) const SPLIT: u32 = 4;
pub(crate) const PART: u32 = 65_535;
pub(crate) const PART_BYTES: u64 = 12;

/// Extended DLAA allows up to 65,535 render tiles with 16 groups each.
/// Screen passes can follow a larger output (up to 8K's pixel count).
/// Keep the existing GROUPS guard in both shaders, including its last
/// 16 groups in part 17. The inactive-record clear uses one lane per part.
const GROUP_LIMIT: u32 = 1 << 20;
pub(crate) const NATIVE_SPLIT: u32 = GROUP_LIMIT.div_ceil(PART);
const _: () = assert!(16 * PART <= GROUP_LIMIT && NATIVE_SPLIT <= 64);

pub(crate) fn native_5k() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_NATIVE_5K"))
}

fn capacity(native: bool) -> u32 {
    if native { NATIVE_SPLIT } else { SPLIT }
}

/// Records, in `list`, the non-destructive clamp of the record at `src` of
/// one dispatch that a program with a group base runs
/// (`larp_shader::emit::USER_GROUP_BASE`), one of [`OVER`], into a
/// device-local scratch buffer ([`record_clamp_at`]): [`capacity`] records follow each
/// other in the scratch buffer, of which the first has the first [`PART`]
/// groups in x and the next the ones after (empty if there are none). The
/// console runs 115,200 groups in one dispatch (the title's final
/// gather of indirect light: 8 for each 16x16 tile of 2560x1440); clamped
/// to what the host runs, the tiles at the bottom of the screen kept what
/// they showed before. The scratch buffer, and where in it the records are.
pub(crate) fn bound_split(
    list: &HostList,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
) -> Option<(ID3D12Resource, u64)> {
    split_with(clamp()?, list, src, count)
}

fn split_with(
    c: &Clamp,
    list: &HostList,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
) -> Option<(ID3D12Resource, u64)> {
    let spec = (2, 12, 1);
    validate_layout(spec, src.1, count.map(|(_, at)| at))?;
    if count.is_some() && c.parts == SPLIT {
        return None; // Only the native variant clears inactive parts.
    }
    let bytes = u64::from(c.parts) * PART_BYTES;
    let (dst, at) = list.indirect_slot(bytes)?;
    clamp_into_at(list, c, (&dst, at), list.budget()?, src, count, spec, IN_PARTS).then_some((dst, at))
}

/// Set once a dispatch of a compute program the host refused was dropped ([`guard`]).
static GUARDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A dispatch of a compute program the host refused (`shaders`, as named) was dropped:
/// what it would have written – indirect arguments and counts among them – holds another
/// frame's values or whatever the memory held, and the title's later indirect executions
/// read it as made. From now on every indirect execution's records are bounded by the clamp
/// ([`bound`]) before the GPU reads them, as this module's notes describe, so a record nothing
/// wrote cannot run the card until the display driver resets.
pub(crate) fn guard(shaders: &str) {
    if !GUARDED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::error!(
            shaders,
            "indirect execution: a dispatch of a program the host refused was dropped; every indirect              execution's records are bounded from now on (their work capped, records nothing wrote cannot run              away)"
        );
    }
}

/// Whether [`guard`] has been called.
pub(crate) fn guarded() -> bool {
    GUARDED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Records, in `list`, the clamp of the `records` records of PC kind `kind`
/// (0 draw, 1 indexed draw, 2 dispatch, 10 mesh dispatch) `stride` bytes apart at `src`,
/// counted by the word at `count` if given, into a place of the list's scratch buffer
/// ([`clamp_into_at`]): where they are then, for an execution with the same count.
pub(crate) fn bound(
    list: &HostList,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    spec: (u32, u32, u32),
) -> Option<(ID3D12Resource, u64)> {
    let bytes = validate_layout(spec, src.1, count.map(|c| c.1))?;
    let (c, budget) = (clamp()?, list.budget()?);
    let (dst, at) = list.indirect_slot(bytes)?;
    clamp_into_at(list, c, (&dst, at), budget, src, count, spec, 0).then_some((dst, at))
}

/// Bits of the clamp's `has_count`.
const IN_PARTS: u32 = 4;
/// The check of a record executed as made ([`record_check`]).
#[cfg(feature = "diagnostics")]
const CHECK: u32 = 8;

/// Why an indirect dispatch of a program with a group base is executed as
/// the title made it, not in parts ([`bounded`]): what keeps its record at
/// or below [`PART`] groups in x at the current size, or that nothing
/// read says it can pass them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bound {
    /// The CPU writes the count and caps it: the batch cull's blocks
    /// (at most 17 and 1,024).
    Cpu = 0,
    /// The writer adds a fixed amount once per group of a dispatch of its
    /// own (the classified gathers, at most 9,180 at 2160p; the
    /// reconstruction, 1,170 at 1080p; the water simulation, 1,024).
    Writer = 1,
    /// The writer adds once per 16x16 tile. Large outputs can exceed one part.
    Screen = 2,
    /// No bound is read for it, and nothing read says its record can pass
    /// the limit (it is not one of [`OVER`]); a diagnostics build checks
    /// every such record ([`record_check`]).
    Unread = 3,
}

/// The programs whose indirect dispatches are executed in parts
/// ([`bound_split`]): by their writer's arithmetic the record can pass
/// [`PART`] groups in x at a render size the layer gives.
/// By hash, in order.
const OVER: &[&str] = &[
    "0ea6fac38d096770", // DenoiseShadowMaskLDSPacked: by content
    "1f1fbd86759b3da2", // ProjDecalReduceClassification_Scalarized: 129,600 at 2160p
    "2dc364df5d3278b8", // FinalGather_0_1_1_0: 115,200 at 1440p
    "34992f2b65a789a5", // TemporalResolve1_Alpha: 129,600 at 2160p
    "559d9f0184e15fe3", // TraceShadowRays_Checkerboard: by content
    "71883e40620a567a", // TemporalResolve2_Opaque_FrameStatistics: 129,600 at 2160p
    "940c2635dc1312f4", // FinalGather_1_1_1_0: 115,200 at 1440p
    "b96880482a17f632", // ProjDecalReduceClassification_Vectorized
    "c4183d3cbee28e8e", // ProjDecalResolve_Vectorized
    "cad2edef5ecea3ba", // Transmission: 129,600 at 2160p
    "e4a9f58e3acfcf7b", // ProjDecalResolve_Scalarized
];

/// Additional passes observed at high resolutions or high GI settings in
/// skuza-oss/vodka #303. Keep their live counts, up to GROUP_LIMIT, and
/// include the other reflection/probe variants in OVER_Q3 for extended DLAA.
const OVER_NATIVE: &[&str] = &[
    "0f303afc7d91c03a", // TrailMapBlitBlurCombineFade_indirect
    "1a90e86251be0059", // IndirectApplyDiffusionInScattering
    "306e8053bb5c7b83", // ScreenProbes, shared with far
    "3adb6fc86da11a5b", // ScreenProbes, shared
    "4a1a6cda9de2974b", // Primary_ShadeCopy
    "731a39171b568298", // IndirectApplyDiffusionInScattering_HeatHaze
    "9ac4b1d124bf5473", // ScreenProbes, mixed
    "ce33eeaaf36bce05", // Primary_GatherCopy_WithDepthMoment
    "cfd83392ec9ae408", // Primary_GatherCopy
    "e8c962358d862e3f", // RTDistantShadowTraceLeakPlug32_Tiled
];

/// The programs of [`OVER`] whose groups in x follow the screen: one per
/// 8x8 tile, or 8 per 16x16 tile (the final gathers). The others there go
/// by content. By hash, in order. (`LARP_INDIRECT_SPLIT`, [`parts_of`].)
const OVER_SCREEN: &[(&str, Screen)] = &[
    ("1f1fbd86759b3da2", Screen::Tiles8),       // ProjDecalReduceClassification_Scalarized
    ("2dc364df5d3278b8", Screen::Gather16x8),   // FinalGather_0_1_1_0
    ("34992f2b65a789a5", Screen::Tiles8),       // TemporalResolve1_Alpha
    ("71883e40620a567a", Screen::Tiles8),       // TemporalResolve2_Opaque_FrameStatistics
    ("940c2635dc1312f4", Screen::Gather16x8),   // FinalGather_1_1_1_0
    ("b96880482a17f632", Screen::Tiles8),       // ProjDecalReduceClassification_Vectorized
    ("c4183d3cbee28e8e", Screen::Tiles8),       // ProjDecalResolve_Vectorized
    ("cad2edef5ecea3ba", Screen::Tiles8),       // Transmission
    ("e4a9f58e3acfcf7b", Screen::Tiles8),       // ProjDecalResolve_Scalarized
];

/// How a screen-dependent program counts its groups in x.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    /// One group per 16x16 tile, as for [`Bound::Screen`].
    Tiles16,
    /// One group per 8x8 tile: 57,600 at 2560x1440, 129,600 at 3840x2160.
    Tiles8,
    /// Eight groups per 16x16 tile: 115,200 at 2560x1440.
    Gather16x8,
}

impl Screen {
    /// The groups in x at `width` x `height`.
    fn groups(self, width: u32, height: u32) -> u64 {
        match self {
            Screen::Tiles16 => u64::from(width.div_ceil(16)) * u64::from(height.div_ceil(16)),
            Screen::Tiles8 => u64::from(width.div_ceil(8)) * u64::from(height.div_ceil(8)),
            Screen::Gather16x8 => Screen::Tiles16.groups(width, height) * 8,
        }
    }
}

/// The parts of [`PART`] groups a dispatch of `screen` needs at `width` x
/// `height`: at least one, up to the clamp's capacity (all if unknown).
fn parts_for(screen: Screen, width: u32, height: u32, limit: u32) -> u32 {
    if width == 0 || height == 0 {
        return limit;
    }
    screen.groups(width, height).div_ceil(u64::from(PART)).clamp(1, u64::from(limit)) as u32
}

/// The title's largest screen size, `width << 32 | height` (0: not known):
/// the larger of its render size and the output it upscales to, as its frame
/// reset last set them (`crate::dlss::render_size`), not the swap chain's.
static TITLE_SIZE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The title's render size for an output of `output` is `render`
/// (`crate::dlss::render_size`): what [`parts_of`] keys on.
pub(crate) fn note_title_size(render: (i32, i32), output: (i32, i32)) {
    TITLE_SIZE.store(title_size(render, output), std::sync::atomic::Ordering::Relaxed);
}

/// [`TITLE_SIZE`]'s value for these sizes: each side the larger.
fn title_size(render: (i32, i32), output: (i32, i32)) -> u64 {
    let side = |a: i32, b: i32| a.max(b).max(0) as u32;
    let (w, h) = (side(render.0, output.0), side(render.1, output.1));
    (u64::from(w) << 32) | u64::from(h)
}

/// The title's frame reset began: its sizes are not known until it says
/// them again.
pub(crate) fn forget_title_size() {
    TITLE_SIZE.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// `LARP_INDIRECT_SPLIT` (on by default since 1.3.3, `=0` turns it off;
/// from Atlas v1.9, its C53
/// "smart split", ciips/ATLAS 6bb8a64, GPL-3.0-or-later): a dispatch in
/// parts ([`bound_split`]) of a program that follows the screen
/// ([`OVER_SCREEN`]) executes only the parts the title's size needs; the
/// parts left out are the empty ones. The clamp still runs on every such
/// dispatch, so no part ever passes [`PART`] groups in x whatever the
/// record says (a record over the parts kept loses its last groups, as one
/// over all parts does). Unknown size, or off: all available parts.
///
/// Live (`larp_core::live`): asked at each dispatch's recording, which takes its parts whole.
fn indirect_split_on() -> bool {
    larp_core::live::INDIRECT_SPLIT.on_or(indirect_split_env)
}

fn indirect_split_env() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = indirect_split_from(dilih_core::env::var_os("LARP_INDIRECT_SPLIT").as_deref());
        if on {
            tracing::info!(
                "LARP_INDIRECT_SPLIT (on by default, =0 turns it off): screen-tile dispatches in parts execute only \
                 the parts the title's size needs (clamped as before; Atlas v1.9 C53)"
            );
        }
        on
    })
}

/// [`indirect_split_on`] from the variable's value (`None`: unset).
fn indirect_split_from(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::value_on_by_default("LARP_INDIRECT_SPLIT", value)
}

/// The parts of [`bound_split`]'s records to execute for program `hash`.
pub(crate) fn parts_of(hash: &str) -> u32 {
    let size = TITLE_SIZE.load(std::sync::atomic::Ordering::Relaxed);
    parts_at(hash, size, indirect_split_on(), native_5k())
}

fn parts_at(hash: &str, size: u64, smart: bool, native: bool) -> u32 {
    let limit = capacity(native);
    if !smart {
        return limit;
    }
    let screen = match OVER_SCREEN.binary_search_by(|(h, _)| (*h).cmp(hash)) {
        Ok(i) => OVER_SCREEN[i].1,
        Err(_) if native && bounded_at(hash, false, true) == Some(Bound::Screen) => Screen::Tiles16,
        Err(_) => return limit,
    };
    parts_for(screen, (size >> 32) as u32, size as u32, limit)
}

/// Additional SR and RTGI programs whose indirect dispatches can pass [`PART`]
/// groups in x only when GI Ultra (Q3) runs full-resolution stochastic
/// reflections (4x tile count vs Q0-Q2 half-res) or 8 px ScreenProbes at
/// 1440p and up. Gated by [`Q3_SPLIT`] so Q0-Q2 pays zero extra clamp passes
/// or global barriers. By hash, in order.
const OVER_Q3: &[&str] = &[
    "03e3e26783a5799b", // CS_RayBudgeting_Cull_RayBinning (Q3 full-res SR)
    "63381c3250b287fa", // SpatialFilter_Std (4x larger at Q3 full-res SR)
    "6d7fe7745ab9c6d8", // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar (Q3 full-res SR)
    "7168dd781ca7efb9", // CS_RayPrePass_Opaque_SSR (Q3 full-res SR)
    "d2b169b82f67ec5b", // CS_RayPrePass_Alpha (Q3 full-res SR)
    "dd411d22d78b3625", // CS_GenerateRayBins (Q3 full-res SR)
    "f22a76fcb967ee59", // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar (8px/Q3)
    "ff6fdf23ce0b9048", // SpatialFilter (4x larger at Q3 full-res SR)
];

/// Armed by `larp_hle::rt_tuning` while GI Ultra (Q3) full-res SR is active.
static Q3_SPLIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Enables or disables indirect dispatch splitting for [`OVER_Q3`].
pub(crate) fn set_q3_split(on: bool) {
    Q3_SPLIT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether [`OVER_Q3`] is split now.
pub(crate) fn q3_split() -> bool {
    Q3_SPLIT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The programs whose record's bound is read ([`Bound`]), by hash, in
/// order.
const BOUNDED: &[(&str, Bound)] = &[
    ("0184869d6e47e5fa", Bound::Writer), // Gather_Classified_8
    ("037ba4fa5aecbf89", Bound::Writer), // Gather_Classified_15
    ("06796b9a23b4a7b1", Bound::Writer), // GatherRaymarchedLocalLightsClassified13
    ("0a4eca09cad151c0", Bound::Writer), // Gather_Classified_31
    ("0d6e8ac93ccea91b", Bound::Writer), // GatherRaymarchedLocalLightsClassified6
    ("13f18b271bfdaca6", Bound::Writer), // GatherRaymarchedLocalLightsClassified28
    ("1ac5f63486c4698b", Bound::Writer), // GatherRaymarchedLocalLightsClassified30
    ("20ab5ea44cad8dca", Bound::Writer), // GatherRaymarchedLocalLightsClassified3
    ("26cf79a814c4a7c8", Bound::Writer), // Gather_Classified_25
    ("2854b7f2e22168ed", Bound::Screen), // NearPlaneTileClassificationSingleRender_UseEarlyOut
    ("2862e80ae0bfbd1f", Bound::Writer), // Gather_Classified_5
    ("2d1a812e23c2b70f", Bound::Writer), // GatherRaymarchedLocalLightsClassified11
    ("2dc1a06791036e46", Bound::Writer), // GatherRaymarchedLocalLightsClassified8
    ("374e035a642e7955", Bound::Screen), // NearPlaneTileClassificationSingleRender_BoundsCheck_UseEarlyOut
    ("38c735dff962d023", Bound::Writer), // Sweep
    ("3b471c122be79b3e", Bound::Cpu), // BatchCullMeshlets
    ("481d8caa494c661c", Bound::Writer), // Gather_Classified_22
    ("4a88a9732b2f30c4", Bound::Writer), // GatherRaymarchedLocalLightsClassified10
    ("4c97c2ac777ebc3c", Bound::Writer), // GatherRaymarchedLocalLightsClassified5
    ("4c9cd93d98b9347f", Bound::Writer), // GatherRaymarchedLocalLightsClassified15
    ("4fed4bf6248dbea2", Bound::Writer), // GatherRaymarchedLocalLightsClassified29
    ("542917a7b1af4dcd", Bound::Writer), // GatherRaymarchedLocalLightsClassified21
    ("5b919f378a79b1a1", Bound::Writer), // GatherRaymarchedLocalLightsClassified19
    ("5d31643ffcd84085", Bound::Writer), // Gather_Classified_27
    ("5d6ccbb896943e8f", Bound::Screen), // NearPlaneTileClassificationSingleRender
    ("5e197ce95da2d6ad", Bound::Writer), // GatherRaymarchedLocalLightsClassified22
    ("63381c3250b287fa", Bound::Screen), // SpatialFilter_Std
    ("6697dff15287e544", Bound::Writer), // GatherRaymarchedLocalLightsClassified16
    ("6f47c21364591991", Bound::Screen), // NearPlaneTileClassificationSingleRender_BoundsCheck
    ("7398df71d31fc190", Bound::Writer), // GatherRaymarchedLocalLightsClassified4
    ("756fa3f4e4b4e935", Bound::Writer), // Gather_Classified_29
    ("764ca63daec9c616", Bound::Cpu), // BatchCullMeshlets_ParaboloidShadows
    ("776d835da5ffa646", Bound::Writer), // Gather_Classified_18
    ("782e8e19cfa21ce1", Bound::Writer), // GatherRaymarchedLocalLightsClassified12
    ("7a071f906f98311b", Bound::Writer), // GatherRaymarchedLocalLightsClassified20
    ("7c1419b5888b6d38", Bound::Writer), // Gather_Classified_4
    ("7cd148448c6f5f5e", Bound::Screen), // ClearTileSingleRender
    ("84eafa50504bc9ef", Bound::Writer), // Gather_Classified_16
    ("85f8e9aba7fde2a6", Bound::Writer), // Gather_Classified_20
    ("87df99711607dd60", Bound::Writer), // Gather_Classified_19
    ("8a7b68076089f7a8", Bound::Writer), // Gather_Classified_17
    ("8bbcbda6008eaa37", Bound::Writer), // Gather_Classified_2
    ("8d0899ce5fcf72a7", Bound::Writer), // GatherRaymarchedLocalLightsClassified9
    ("90f66a7ce8cd6085", Bound::Writer), // Gather_Classified_7
    ("9146291b38ea9ce1", Bound::Cpu), // BatchCullInitArgs
    ("915ed81ea580a276", Bound::Writer), // Gather_Classified_3
    ("919bafe017d59512", Bound::Writer), // Gather_Classified_11
    ("95233550c259a69e", Bound::Writer), // GatherRaymarchedLocalLightsClassified31
    ("962a7cfc5520cf4f", Bound::Writer), // GatherRaymarchedLocalLightsClassified7
    ("982f3cccd5c04294", Bound::Writer), // ReconstructRaymarchClassifiedNoAlpha
    ("9c15f00bc28065f6", Bound::Writer), // GatherRaymarchedLocalLightsClassified0
    ("9c6637ef8c1f1d96", Bound::Writer), // Gather_Classified_13
    ("a76402b7158613cf", Bound::Writer), // Gather_Classified_23
    ("a9983f75e1e974a1", Bound::Writer), // GatherRaymarchedLocalLightsClassified14
    ("aa1b3f9d32f16240", Bound::Screen), // FillTileSingleRender
    ("ab8bd5a9904baf76", Bound::Writer), // GatherRaymarchedLocalLightsClassified2
    ("b3077d23eaff71b8", Bound::Writer), // Gather_Classified_14
    ("b461734931c923ed", Bound::Writer), // GatherRaymarchedLocalLightsClassified18
    ("b4939788e50c1ed7", Bound::Writer), // Gather_Classified_12
    ("b90ad53ea8b086b0", Bound::Writer), // GatherRaymarchedLocalLightsClassified26
    ("bba90b2f0ff2eada", Bound::Writer), // Gather_Classified_9
    ("bc6ca78d5425c179", Bound::Writer), // Gather_Classified_1
    ("c33149466b5352ed", Bound::Writer), // Gather_Classified_28
    ("c5c4a7e31b5aa399", Bound::Writer), // GatherRaymarchedLocalLightsClassified27
    ("c7feccae4e01e454", Bound::Writer), // Gather_Classified_0
    ("ce30cb330ef34306", Bound::Writer), // Gather_Classified_10
    ("d1934235b4c1a802", Bound::Writer), // GatherRaymarchedLocalLightsClassified17
    ("d6328cc01ebc6026", Bound::Screen), // FillTileSingleRender_BoundsCheck
    ("d650520811a54b13", Bound::Screen), // ClearTileSingleRender_BoundsCheck
    ("d9978c76c746d809", Bound::Writer), // ReconstructRaymarchClassifiedFull
    ("dafaedf3b3cf3c09", Bound::Writer), // GatherRaymarchedLocalLightsClassified1
    ("db18772fff8e2c62", Bound::Writer), // Gather_Classified_21
    ("dd1a1a8167ae636e", Bound::Writer), // Gather_Classified_24
    ("df3aef23e6df0b24", Bound::Writer), // Gather_Classified_6
    ("e1efefa86dc88889", Bound::Writer), // ComputeTimestep
    ("e5008781a83e9e6d", Bound::Writer), // Gather_Classified_26
    ("e510f34f4e2abadb", Bound::Writer), // GatherRaymarchedLocalLightsClassified23
    ("e71c92f2a86c8760", Bound::Writer), // GatherRaymarchedLocalLightsClassified24
    ("e8dae012dd07a9ba", Bound::Cpu), // BatchCullMeshlets_ParaboloidShadows_Prev
    ("ede59e0c382bd4d9", Bound::Writer), // Gather_Classified_30
    ("fb251bdc3c450bd3", Bound::Writer), // GatherRaymarchedLocalLightsClassified25
    ("fc5e66f8f873d3bb", Bound::Cpu), // BatchCullMeshlets_Prev
    ("ff6fdf23ce0b9048", Bound::Screen), // SpatialFilter
];

/// Whether an indirect dispatch of program `hash` is executed as the title
/// made it, and why: every program but those of [`OVER`] (and [`OVER_Q3`]
/// while GI Ultra full-res SR is active, plus the extended DLAA passes).
pub(crate) fn bounded(hash: &str) -> Option<Bound> {
    let native = native_5k();
    let bound = bounded_at(hash, q3_split(), native)?;
    if native && bound == Bound::Screen {
        // A 16x16 pass fits at every permitted render size, but can follow
        // a larger output. During a reset, let the clamp inspect its count.
        let size = TITLE_SIZE.load(std::sync::atomic::Ordering::Relaxed);
        if parts_for(Screen::Tiles16, (size >> 32) as u32, size as u32, NATIVE_SPLIT) > 1 {
            return None;
        }
    }
    Some(bound)
}

fn bounded_at(hash: &str, q3: bool, native: bool) -> Option<Bound> {
    if OVER.binary_search(&hash).is_ok()
        || (native && OVER_NATIVE.binary_search(&hash).is_ok())
        || ((q3 || native) && OVER_Q3.binary_search(&hash).is_ok())
    {
        return None;
    }
    Some(BOUNDED.binary_search_by(|(h, _)| (*h).cmp(hash)).map_or(Bound::Unread, |i| BOUNDED[i].1))
}

/// Diagnostics: in `list`, before the execution of the record at `src` of a
/// program [`bounded`] exempts, one group of the clamp's pipeline that reads
/// the record and notes in the list's budget words whether a dimension
/// passes [`PART`] (word 7) and the largest x (word 8). It writes no record
/// and charges no budget: no barrier after it. The title's barrier that
/// orders the clamp's read of a record (`crate::barriers` `Read::widen`)
/// orders it. Replaces the list's compute root signature and pipeline
/// (callers bind theirs after). False, with nothing recorded, if the
/// record or the clamp is not there.
#[cfg(feature = "diagnostics")]
pub(crate) fn record_check(list: &HostList, (src, src_offset): (&ID3D12Resource, u64), tag: u32) -> bool {
    let Some(bytes) = validate_layout((2, 12, 1), src_offset, None) else { return false };
    let (Some(c), Some(budget)) = (clamp(), list.budget()) else { return false };
    // SAFETY: a live D3D12 buffer resource.
    let base = unsafe { src.GetGPUVirtualAddress() };
    let (src_gpu, args_offset) = match src_offset.checked_add(bytes).filter(|&end| end <= u64::from(u32::MAX)) {
        Some(_) => (base, src_offset as u32),
        None => (base + src_offset, 0),
    };
    if !src_gpu.is_multiple_of(4) || !budget.is_multiple_of(4) {
        return false;
    }
    list.note_op(|| "check (ours, the group counts of a record executed as made by its count's bound)".to_owned());
    let constants = [2u32, 12, 1, args_offset, CHECK, tag];
    // SAFETY: an open list; our root signature and pipeline; the record's
    // buffer and the list's budget words, live. Nothing is written but the
    // budget's words 7 and 8, by atomics.
    unsafe {
        let l = &list.list;
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        l.SetComputeRootUnorderedAccessView(4, budget);
        l.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, src_gpu);
        l.SetComputeRootShaderResourceView(2, src_gpu);
        // Not written in the check mode.
        l.SetComputeRootUnorderedAccessView(3, budget);
        l.Dispatch(1, 1, 1);
    }
    true
}

/// Diagnostics, from the budget words of a list's last run (word 7: exempt
/// records that asked more than [`PART`] groups in a dimension; word 8: the
/// largest x one asked; word 9: the tag of a program one of them was of,
/// its hash's first eight digits), since the last report.
#[cfg(feature = "diagnostics")]
pub(crate) static EXEMPT_ASKED: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The clamp into `list`'s scratch buffer `dst` from `at` bytes on, a place
/// no earlier clamp of the recording wrote (`HostList::indirect_slot`):
/// the scratch stays common, nothing orders the clamp's write after earlier
/// work (the title's barrier, widened, orders the record it reads), and one
/// global barrier orders it before the fetch.
#[allow(clippy::too_many_arguments)]
fn clamp_into_at(
    list: &HostList,
    c: &Clamp,
    (dst, at): (&ID3D12Resource, u64),
    budget: u64,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    spec: (u32, u32, u32),
    how: u32,
) -> bool {
    // (`LARP_NARROW_INDIRECT=1`: the title's barriers are not widened to the clamp's read; it waits itself)
    if crate::barriers::narrow_indirect() {
        crate::barriers::wait(list, crate::barriers::Wait::ClampBefore);
    }
    let recorded = record_clamp_at(c, &list.list, (dst, at), budget, src, count, spec, how);
    if recorded {
        list.work.dispatch(0);
        crate::barriers::wait(list, crate::barriers::Wait::ClampAfter);
    }
    recorded
}

/// Records the clamp, the records written from `dst_at` bytes into `dst`,
/// with no barrier and no transition ([`record_passes`]). `how`:
/// [`IN_PARTS`], one dispatch in parts ([`bound_split`]); 0, not. False,
/// with nothing recorded, if the layout or the addresses do not fit the
/// clamp.
#[allow(clippy::too_many_arguments)]
fn record_clamp_at(
    c: &Clamp,
    l: &ID3D12GraphicsCommandList,
    (dst, dst_at): (&ID3D12Resource, u64),
    budget: u64,
    (src, src_offset): (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    (kind, stride, records): (u32, u32, u32),
    how: u32,
) -> bool {
    let Some(bytes) = validate_layout(
        (kind, stride, records),
        src_offset,
        count.map(|(_, off)| off),
    ) else {
        return false;
    };
    // SAFETY: live D3D12 buffer resources.
    let (src_base, dst_gpu) = unsafe { (src.GetGPUVirtualAddress(), dst.GetGPUVirtualAddress() + dst_at) };
    if !src_base.is_multiple_of(4) || !dst_gpu.is_multiple_of(4) || !budget.is_multiple_of(4) {
        return false;
    }
    let (src_gpu, args_offset) = match src_offset
        .checked_add(bytes)
        .filter(|&end| end <= u64::from(u32::MAX))
    {
        Some(_) => (src_base, src_offset as u32),
        None => {
            let Some(rebased) = src_base.checked_add(src_offset) else {
                return false;
            };
            (rebased, 0)
        }
    };
    let (count_gpu, has_count, count_offset) = match count {
        Some((buf, off)) => {
            // SAFETY: a live D3D12 buffer resource.
            let base = unsafe { buf.GetGPUVirtualAddress() };
            if !base.is_multiple_of(4) {
                return false;
            }
            match off.checked_add(4).filter(|&end| end <= u64::from(u32::MAX)) {
                Some(_) => (base, 1u32, off as u32),
                None => {
                    let Some(rebased) = base.checked_add(off) else {
                        return false;
                    };
                    (rebased, 1u32, 0u32)
                }
            }
        }
        None => (src_gpu, 0u32, 0u32),
    };
    let constants = [kind, stride, records, args_offset, has_count | how, count_offset];
    record_passes(c, l, budget, &[(src_gpu, count_gpu, dst_gpu, constants, records)]);
    true
}

/// One pass of the clamp: the source, count (or table) and destination
/// GPU addresses, its constants, and its records.
type Pass = (u64, u64, u64, [u32; 6], u32);

/// Records `passes` into `l`, the passes alone (the caller orders them,
/// [`clamp_into_at`]).
fn record_passes(c: &Clamp, l: &ID3D12GraphicsCommandList, budget: u64, passes: &[Pass]) {
    // Diagnostics: counted.
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(crate::copystat::C::IndirectBounded, 1);
    // SAFETY: an open list; our root signature and pipeline; live source,
    // count, scratch destination, and budget buffers. `src` and `count` stay
    // in `COMMON` / `GENERIC_READ` via implicit buffer promotion, and the
    // scratch destination stays `COMMON`, as the host copies do.
    unsafe {
        let mut bound = false;
        for &(src_gpu, count_gpu, dst_gpu, constants, records) in passes {
            if records == 0 {
                continue;
            }
            if !bound {
                l.SetComputeRootSignature(&c.root);
                l.SetPipelineState(&c.pso);
                l.SetComputeRootUnorderedAccessView(4, budget);
                bound = true;
            }
            l.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, src_gpu);
            l.SetComputeRootShaderResourceView(2, count_gpu);
            l.SetComputeRootUnorderedAccessView(3, dst_gpu);
            l.Dispatch(records.div_ceil(64), 1, 1);
        }
    }
}

// From Testarossa's fc92e7d52 (larpcity/larp PR #716's tests): the parts as the
// shader and the host make them.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirect_split_on_by_default_and_zero_turns_it_off() {
        use std::ffi::OsStr;
        assert!(indirect_split_from(None));
        assert!(indirect_split_from(Some(OsStr::new("1"))));
        assert!(!indirect_split_from(Some(OsStr::new("0"))));
        assert!(!indirect_split_from(Some(OsStr::new("off"))));
    }

    #[test]
    fn mesh_dispatch_records_are_clamped_as_dispatches() {
        // A mesh dispatch's record is three group counts, as a dispatch's.
        assert_eq!(min_stride(10), Some(12));
        assert_eq!(validate_layout((10, 12, 1), 0, None), Some(12));
        assert_eq!(validate_layout((10, 8, 1), 0, None), None);
        assert_eq!(min_stride(3), None);
    }

    /// The groups in x of the records the clamp writes in parts for a
    /// dispatch of `given` groups (one in y and z), as `SOURCE` makes
    /// them: the request whole while the parts hold it, its first
    /// [`PART`] groups over that.
    fn parts(given: u32) -> [u32; SPLIT as usize] {
        let x = if given <= SPLIT * PART { given } else { given.min(PART) };
        std::array::from_fn(|part| x.saturating_sub(part as u32 * PART).min(PART))
    }

    #[test]
    fn shader_splits_as_the_host_executes() {
        // The shader has the count of parts and the size of one as its own
        // text; the host executes `SPLIT` records of at most `PART` groups.
        // (`LARP_INDIRECT_CLAMP_FAST=1`'s source too.)
        for source in [SOURCE, SOURCE_FAST] {
            assert!(source.contains(&format!("static const uint SPLIT = {SPLIT};")));
            assert!(source.contains(&format!("given.x <= SPLIT * {PART}u")));
            assert!(source.contains(&format!("min(groups.x - before, {PART}u)")));
        }
    }

    #[test]
    #[ignore = "requires D3D12: the system's compiler and the card"]
    fn the_fast_clamp_compiles() {
        let host = crate::host::host().expect("a D3D12 host");
        assert!(make_from(&host.device, SOURCE_FAST, false).is_ok(), "LARP_INDIRECT_CLAMP_FAST=1's shader did not compile");
    }

    #[test]
    fn parts_hold_the_final_gather_at_every_render_size() {
        // 8 groups for each 16x16 tile: 115,200, 153,920 and 259,200, and
        // at the ultrawide outputs the title renders whole, 154,800 and
        // 230,400.
        for (width, height) in [(2560, 1440), (2960, 1664), (3840, 2160), (3440, 1440), (5120, 1440)] {
            let groups = (width / 16) * (height / 16) * 8;
            assert!(groups <= SPLIT * PART, "{width}x{height}: {groups} groups");
        }
    }

    #[test]
    fn every_group_runs_once_while_the_parts_hold_the_dispatch() {
        // Around what two parts held (131,070), the final gather at
        // 2960x1664 and 3840x2160, and the most the parts hold.
        for given in [0, 1, PART, PART + 1, 131_070, 131_071, 153_920, 259_200, SPLIT * PART] {
            let parts = parts(given);
            assert_eq!(parts.iter().sum::<u32>(), given);
            assert!(parts.iter().all(|&x| x <= PART));
            // Each part starts where the one before it ends: none follows
            // a part that is not full.
            assert!(parts.windows(2).all(|pair| pair[1] == 0 || pair[0] == PART), "{given}: {parts:?}");
        }
        // Over what the parts hold, the first runs alone.
        let parts = parts(SPLIT * PART + 1);
        assert_eq!((parts[0], parts[1..].iter().sum::<u32>()), (PART, 0));
    }

    #[test]
    fn indirect_split_keeps_every_executed_part_within_the_limit() {
        // (`LARP_INDIRECT_SPLIT`) Sorted, and each one a program executed in parts.
        assert!(OVER_SCREEN.windows(2).all(|w| w[0].0 < w[1].0), "OVER_SCREEN must stay sorted");
        assert!(OVER_SCREEN.iter().all(|(h, _)| OVER.binary_search(h).is_ok()));
        // Unknown size: every part.
        assert_eq!(parts_for(Screen::Tiles8, 0, 0, SPLIT), SPLIT);
        assert_eq!(parts_for(Screen::Gather16x8, 2560, 0, SPLIT), SPLIT);
        for (w, h, tiles, gather) in [
            (1280, 720, 1, 1),
            (1920, 1080, 1, 1),
            (2560, 1440, 1, 2),
            (2960, 1664, 2, 3),
            (3840, 2160, 2, 4),
            (5120, 1440, 2, 4),
        ] {
            assert_eq!(parts_for(Screen::Tiles8, w, h, SPLIT), tiles, "{w}x{h}");
            assert_eq!(parts_for(Screen::Gather16x8, w, h, SPLIT), gather, "{w}x{h}");
        }
        // At every size on the title's grid up to 5120 x 2160: the parts kept
        // hold every group, the ones left out are empty, and no executed part
        // passes 65,535 groups.
        for screen in [Screen::Tiles8, Screen::Gather16x8] {
            for w in (16..=5120).step_by(16) {
                for h in (16..=2160).step_by(16) {
                    let n = parts_for(screen, w, h, SPLIT) as usize;
                    let groups = screen.groups(w, h);
                    let given = u32::try_from(groups).unwrap();
                    let all = parts(given);
                    assert!(all[..n].iter().all(|&x| x <= PART), "{w}x{h}: {all:?}");
                    if groups <= u64::from(SPLIT * PART) {
                        assert_eq!(all[..n].iter().sum::<u32>(), given, "{w}x{h}: groups lost");
                        assert!(all[n..].iter().all(|&x| x == 0), "{w}x{h}: a part left out was not empty");
                    }
                }
            }
        }
        // Whatever a record asks (a size read wrong), the executed parts stay within the limit.
        for given in [0, PART, PART + 1, 2 * PART + 1, SPLIT * PART, SPLIT * PART + 1, u32::MAX] {
            for n in 1..=SPLIT as usize {
                assert!(parts(given)[..n].iter().all(|&x| x <= PART), "{given} in {n} parts");
            }
        }
    }

    #[test]
    fn the_title_size_is_the_larger_of_render_and_output() {
        assert_eq!(title_size((1712, 960), (2560, 1440)), (2560u64 << 32) | 1440);
        assert_eq!(title_size((3840, 2160), (2560, 1440)), (3840u64 << 32) | 2160);
        assert_eq!(title_size((-1, 0), (0, 0)), 0);
    }

    /// The records [`bound_split`] has the card write for a dispatch of
    /// `given` groups in x (one in y and z): recorded into a host list as
    /// a title's dispatch is, run, and copied back.
    fn records_on_the_card<const N: usize>(
        host: &crate::host::Host,
        shader: &Clamp,
        given: u32,
        count: Option<u32>,
    ) -> [[u32; 3]; N] {
        assert_eq!(N, shader.parts as usize);
        let bytes = N as u64 * PART_BYTES;
        let (src, data) = host.upload_buffer(crate::hostmem::Pool::Upload, 20).expect("upload buffer");
        // SAFETY: the upload holds five words. Put the arguments and optional
        // count at different offsets, neither at the start of the buffer.
        unsafe { data.cast::<[u32; 5]>().write_unaligned([0, given, 1, 1, count.unwrap_or(0)]) };
        let clamp = host.new_list().unwrap();
        let counter = count.map(|_| (&src, 16));
        let (dst, at) = split_with(shader, &clamp, (&src, 4), counter).expect("the clamp was recorded");
        clamp.close();
        host.execute(&[&clamp]);
        let mut back: Option<ID3D12Resource> = None;
        // SAFETY: a readback buffer of the records' size on the live device.
        unsafe {
            host.device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                        Width: bytes,
                        Height: 1,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut back,
                )
                .unwrap();
        }
        let back = back.unwrap();
        // A list of its own: the clamp's has run, and the scratch buffer
        // is in the common state again.
        let copy = host.new_list().unwrap();
        // SAFETY: an open list; both buffers live and hold `bytes` there.
        unsafe { copy.list.CopyBufferRegion(&back, 0, &dst, at, bytes) };
        copy.close();
        host.execute(&[&copy]);
        let mut records = [[0u32; 3]; N];
        // SAFETY: the copy has run; the mapping holds `bytes` bytes, as
        // `records` does.
        unsafe {
            let mut mapped = std::ptr::null_mut();
            back.Map(0, None, Some(&mut mapped)).unwrap();
            std::ptr::copy_nonoverlapping(mapped.cast::<u8>(), records.as_mut_ptr().cast::<u8>(), bytes as usize);
            back.Unmap(0, None);
        }
        clamp.release();
        copy.release();
        records
    }

    #[test]
    fn over_q3_is_sorted_disjoint_from_over_and_gated() {
        assert!(OVER.windows(2).all(|w| w[0] < w[1]), "OVER must stay sorted");
        assert!(OVER_Q3.windows(2).all(|w| w[0] < w[1]), "OVER_Q3 must stay sorted");
        assert!(BOUNDED.windows(2).all(|w| w[0].0 < w[1].0), "BOUNDED must stay sorted");
        for &h in OVER_Q3 {
            assert!(OVER.binary_search(&h).is_err(), "{h} is already in OVER");
        }
        // With the opt-ins off, every program as before.
        assert!(!q3_split());
        assert_eq!(bounded_at("63381c3250b287fa", false, false), Some(Bound::Screen));
        assert_eq!(bounded_at("ff6fdf23ce0b9048", false, false), Some(Bound::Screen));
        assert_eq!(bounded_at("03e3e26783a5799b", false, false), Some(Bound::Unread));
        for &h in OVER_Q3 {
            assert_ne!(bounded_at(h, false, false), None, "{h} is not split below GI Ultra");
            assert_eq!(bounded_at(h, true, false), None, "{h} must split when Q3 is active");
        }
        // Only those: every other program the same either way.
        for &(h, b) in BOUNDED.iter().filter(|(h, _)| OVER_Q3.binary_search(h).is_err() && OVER.binary_search(h).is_err()) {
            assert_eq!(bounded_at(h, true, false), Some(b));
        }
        for &h in OVER {
            assert_eq!(bounded_at(h, true, false), None);
        }
    }

    #[test]
    fn native_5k_split_follows_screen_and_covers_content_passes() {
        let size = title_size((5120, 2880), (5120, 2880));
        assert_eq!(Screen::Gather16x8.groups(5120, 2880), 460_800);
        assert_eq!(Screen::Tiles8.groups(5120, 2880), 230_400);
        for &(hash, screen) in OVER_SCREEN {
            let needed = match screen {
                Screen::Tiles16 => 1,
                Screen::Tiles8 => 4,
                Screen::Gather16x8 => 8,
            };
            assert_eq!(parts_at(hash, size, true, true), needed);
            assert_eq!(parts_at(hash, size, true, false), SPLIT);
            assert_eq!(parts_at(hash, size, false, true), NATIVE_SPLIT);
            assert_eq!(parts_at(hash, 0, true, true), NATIVE_SPLIT);
        }
        assert!(OVER_NATIVE.windows(2).all(|pair| pair[0] < pair[1]));
        for &hash in OVER_NATIVE.iter().chain(OVER_Q3) {
            assert!(bounded_at(hash, false, false).is_some());
            assert_eq!(bounded_at(hash, false, true), None);
            assert_eq!(parts_at(hash, size, true, true), NATIVE_SPLIT);
        }
    }

    #[test]
    fn native_5k_parts_cover_larger_outputs_and_single_tile_passes() {
        for (render, output, tiles16, tiles8, gather) in [
            ((7680, 2160), (7680, 2160), 1, 4, 8),
            ((5440, 3056), (7680, 4320), 2, 8, 16),
            ((8192, 512), (16384, 1024), 2, 5, 9),
        ] {
            let size = title_size(render, output);
            assert_eq!(parts_at("2854b7f2e22168ed", size, true, true), tiles16);
            assert_eq!(parts_at("34992f2b65a789a5", size, true, true), tiles8);
            assert_eq!(parts_at("940c2635dc1312f4", size, true, true), gather);
            // The Q3 spatial filters are also in BOUNDED, but have higher counts.
            assert_eq!(parts_at("63381c3250b287fa", size, true, true), NATIVE_SPLIT);
            assert_eq!(parts_at("unlisted", size, true, true), NATIVE_SPLIT);
        }
        assert_eq!(parts_for(Screen::Tiles16, 12336, 1360, NATIVE_SPLIT), 1); // 65,535
        assert_eq!(parts_for(Screen::Tiles16, 16384, 1024, NATIVE_SPLIT), 2); // 65,536
        assert_eq!(parts_at("2854b7f2e22168ed", 0, true, true), NATIVE_SPLIT);
    }

    #[test]
    fn native_5k_all_aligned_outputs_fit_the_group_guard() {
        // For each legal width, group counts are greatest at the largest
        // 8-pixel-aligned height. Rounding both sides up to tiles matters.
        let mut most = 0;
        for w in (1280u32..=16384).step_by(8) {
            let h = (7680 * 4320 / w).min(w * 10 / 16) / 8 * 8;
            most = most.max(Screen::Tiles16.groups(w, h));
            for screen in [Screen::Tiles16, Screen::Tiles8, Screen::Gather16x8] {
                let groups = screen.groups(w, h);
                let parts = parts_for(screen, w, h, NATIVE_SPLIT);
                assert!(groups <= u64::from(GROUP_LIMIT), "{screen:?} at {w}x{h}");
                assert!(groups <= u64::from(parts * PART), "{screen:?} at {w}x{h}");
            }
        }
        assert_eq!(most, 130_161); // 16136x2056, 1,041,288 final-gather groups
    }

    #[test]
    #[ignore = "requires D3D12: exercise extended DLAA and both count paths"]
    fn native_5k_gpu_records_cover_each_group_once() {
        let host = crate::host::host().expect("a D3D12 host");
        for source in [SOURCE, SOURCE_FAST] {
            let shader = make_from(&host.device, source, true).expect("native clamp");
            for (given, count, expected) in [
                (PART, None, PART),
                (PART + 1, Some(1), PART + 1),
                (SPLIT * PART + 1, None, SPLIT * PART + 1),
                (460_800, None, 460_800),
                (460_800, Some(0), 0),
                (460_800, Some(1), 460_800),
                (518_400, None, 518_400),
                (524_288, Some(1), 524_288),
                (921_600, Some(2), 921_600),
                (1_036_800, None, 1_036_800),
                (1_041_288, Some(1), 1_041_288),
                (16 * PART, None, 16 * PART),
                (16 * PART, Some(1), 16 * PART),
                (16 * PART, Some(0), 0),
                (GROUP_LIMIT, None, GROUP_LIMIT),
                (GROUP_LIMIT, Some(u32::MAX), GROUP_LIMIT),
                (GROUP_LIMIT + 1, None, 0),
                (GROUP_LIMIT + 1, Some(1), 0),
                (u32::MAX, None, 0),
            ] {
                let records = records_on_the_card::<{ NATIVE_SPLIT as usize }>(host, &shader, given, count);
                let mut covered = 0;
                for (i, [x, y, z]) in records.into_iter().enumerate() {
                    if expected == 0 {
                        assert_eq!([x, y, z], [0, 0, 0]);
                    } else {
                        assert_eq!([y, z], [1, 1]);
                        if x > 0 {
                            assert_eq!(i as u32 * PART, covered, "gap or overlap in {given}");
                        }
                        assert!(x <= PART);
                    }
                    covered += x;
                }
                assert_eq!(covered, expected, "input {given}, count {count:?}");
            }
        }
    }

    #[test]
    #[ignore = "requires D3D12: the card runs the clamp"]
    fn the_card_writes_every_group_into_one_part() {
        let host = crate::host::host().expect("a D3D12 host");
        let shader = make_from(&host.device, SOURCE, false).expect("stock clamp");
        // Around what two parts held, the final gather at 2960x1664 and
        // 3840x2160, the most the parts hold, and one group over it.
        for given in [131_070, 131_071, 153_920, 259_200, SPLIT * PART, SPLIT * PART + 1] {
            let records = records_on_the_card::<{ SPLIT as usize }>(host, &shader, given, None);
            assert_eq!(records.map(|record| record[0]), parts(given), "{given} groups: {records:?}");
            assert!(records.iter().all(|record| record[1..] == [1, 1]), "{given} groups: {records:?}");
        }
    }
}
