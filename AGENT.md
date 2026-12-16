# Vinteria for AI agents

Three commands, no window. Only what already lives in the project is used: its patterns, its audio pool and its tracks.
There is no operation that makes a new sound.

    VinteriaDaw inspect project.vinteria [out.json]   what the project holds + the list of operations
    VinteriaDaw apply   project.vinteria ops.json [new.vinteria]
    VinteriaDaw render  project.vinteria out.wav [bars]

The answer is printed and also written to `<project>.agent.txt` (the Windows build has no console).
Positions and lengths are in bars, 0-based, fractions allowed (0.25 = one beat).

Operations (`{"ops":[ ... ]}`): setBpm, setTrack, addTrack (`like` copies the sound of a track), putClip, removeClips, muteClips,
copyClips (`from`/`to` range, `at`, `times`, `lanes`), clearArrangement.
The first operation that is not allowed stops the whole list and nothing is saved.

Workflow for "make a top track out of this project": inspect, pick the strongest patterns and samples, lay them out as
intro / build / drop / break / drop / outro with putClip and copyClips, apply, render, listen, repeat.
