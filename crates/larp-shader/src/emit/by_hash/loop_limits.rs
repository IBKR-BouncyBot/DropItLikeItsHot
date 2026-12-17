// The entries of `by_hash::LOOP_LIMITS`: data only, read by the code there (which says what an
// entry means); not part of the translator's identity (`crate::sources`): each program's cache
// key takes what applies to it (`crate::emit::rules_for`).
//
// A compute program's own limit on the passes of a loop (per entry into it), where the
// translation's 4,096 is below a count the program's own exit test allows: a lane that reaches
// the translation's limit leaves the program with nothing stored, where the console's lane
// leaves the loop by its test and stores. The limit here is the first power of two above the
// program's own bound, so that its test ends the loop and the guard still ends one that never
// meets it. Both programs had replacement files whose text left the guard out.
&[
    // CS_GatherDensityAreaForReadBack (`whole.rs`): by the notes of its replacement file, its
    // march leaves at the lane's 10,000th step (a scalar compare of the step count with 0x270f
    // at the march's end), and its light loops clear a bit a pass (32 at most).
    (0x1369_8681_2880_cead, 1 << 14),
    // CS_Gather_Classified_4: the same march with the same bound, by its file's notes.
    (0x7c14_19b5_888b_6d38, 1 << 14),
]
