# graft new: copying without reflinks (ext4, 100k files)

| | |
| --- | --- |
| machine | cloud VM, AMD EPYC, 4 vCPU, 15 GiB RAM |
| OS | Linux 6.1.158 (Ubuntu 24.04) |
| volume | 24 GiB ext4 loop filesystem, dedicated (reflinks unsupported) |
| graft | before: `main` 5c8b13e; after: this branch |
| git | git version 2.56.1 |
| runs | 7 per method, alternating before/after, each sample preceded and followed by `sync` |
| command | `bench/copy-path/ab.sh --work /mnt/ext4/cp --before ... --after ... --runs 7` |

The harness and its fixtures are described in
[bench/copy-path/README.md](../../../bench/copy-path/README.md); the decision
is [ADR 0056](../../../docs/decisions/0056-copying-on-filesystems-without-reflinks.md).
Raw samples: `ab.csv` here.
