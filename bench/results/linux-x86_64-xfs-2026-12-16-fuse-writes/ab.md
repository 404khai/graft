# FUSE small writes: claims admission cache (ADR 0072)

`write-10k-small` inside a `graft-fuse` workspace on the tree-10k fixture, XFS
loop volume (`graft doctor` reported `reflink supported (FICLONE)` immediately
before), 10 000 files of 1 KiB each. Five rounds, the two builds alternating
which one runs first in each round; the harness is
`graft-bench workloads --workloads write-10k-small --backends fuse --runs 1
--samples 1`, with each build's own `graft` and `graftd` beside each other.

| round | first | second | before (s) | after (s) |
| ---: | --- | --- | ---: | ---: |
| 1 | before | after | 16.75 | 5.46 |
| 2 | after | before | 16.24 | 5.63 |
| 3 | before | after | 12.18 | 5.15 |
| 4 | after | before | 17.69 | 4.59 |
| 5 | before | after | 17.51 | 5.78 |

| | median (s) | range (s) |
| --- | ---: | --- |
| before (main) | 16.75 | 12.18 – 17.69 |
| after | 5.46 | 4.59 – 5.78 |

No run of one set overlaps the other. The work the change removes is
`ClaimsAdmission` opening a SQLite connection and running two queries for every
written file; the op log, the blob store and every durability guarantee are
untouched.

## Per-op cost of the same workload, from `graft stats`

| op | calls | before | after |
| --- | ---: | ---: | ---: |
| `flush` | 10 000 | 662 µs | 166 µs |
| `create` | 10 000 | 288 µs | 210 µs |
| `release` | 10 000 | 89 µs | 59 µs |
| `write` | 10 000 | 10 µs | 6 µs |
| `lookup` | 10 102 | 2 µs | 1 µs |
| `getattr` | 10 002 | 1 µs | 0 µs |

What is left in `create` and `flush` is the op log itself: one record per
operation, committed before the write is acknowledged, at ~163 µs.
