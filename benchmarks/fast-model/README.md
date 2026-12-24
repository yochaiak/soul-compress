# The fast method

Archive version 3 (`--method fast`) against conventional compressors.
[FORMAT.md](../../docs/FORMAT.md#soul-compress-archive-format-version-3) specifies
the method.

| Corpus | Role | Input bytes | Level 1 | Level 2 | Best general-purpose total | Smaller by, level 1 / 2 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Everyday files, 26 | Held out, scored once | 451,304,289 | 124,262,194 | 121,013,090 | 138,438,364 (`xz -9e`) | 10.2% / 12.6% |
| Development files, 50 | Used for tuning | 97,608,824 | 18,586,909 | 17,669,594 | 23,082,268 (`xz -9e`) | 19.5% / 23.4% |

On one thread of an Apple M4 Pro, level 1 restores at 11.2 MB/s and archives at
11.1 MB/s, so the goal of 10 MB/s is met on this computer. That is more than 20 times the speed of
version 2 and 1.4 to 1.6 times that of `7z` PPMd, whose archives are larger. It archives
3.8 times as fast as `xz -9e` and restores 7.7 times more slowly. Level 2 takes 2.4
times as long as level 1 for archives that are 2.6% smaller.

**0 B of this saving is attributable to SOUL Engine.** The method makes no Engine
call. The gain comes from context modelling, a published family of methods, and from
ordinary engineering. The code was written from the literature, without code from
other compressors. This is a product result, not a new compression principle.

## Held-out result: 26 everyday files

- [`heldout-everyday-v1.json`](heldout-everyday-v1.json) fixed the files, commands and
  scoring while the large model was still being tuned.
- [`heldout-everyday-v1.candidate.json`](heldout-everyday-v1.candidate.json) recorded
  the build and the digest of its executable before its first run on any of the files.
- The `scored` files hold the only scored evaluation: the
  [fast method](heldout-everyday-v1.scored-fast.macos-arm64.json),
  [`xz`, `zstd`, `bzip2` and `7z`](heldout-everyday-v1.scored-general.macos-arm64.json),
  [`brotli` and version 2](heldout-everyday-v1.scored-slow.macos-arm64.json) and
  [`zpaq`](heldout-everyday-v1.scored-zpaq.macos-arm64.json).
- The model has not changed since. A [later build](heldout-everyday-v1.after-scoring.macos-arm64.json)
  reserves its buffers differently, to save memory. All 52 of its archives are identical
  to the scored ones, and so are those of version 0.3.1.

The author chose the files by kind, name and size and kept this custody without an
outside reviewer. The history that shows the order of these steps
[is not public](../README.md#what-you-cannot-check-here), so readers cannot check it.
The terminal stopped the first start of the evaluation within
minutes, before any result was written or shown. It was started again with the same
executable.

| File | Input | soul-fast-1 | soul-fast-2 | soul-cm-4 | xz-9e | zstd-19 | zstd-22-long | brotli-11-lw24 | bzip2-9 | 7z-ppmd | zpaq-m5 | against best general |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| git-2.47.1.tar | 48,209,920 | 6,212,166 | 5,950,130 | 5,207,158 | 7,390,404 | 7,743,021 | 7,545,826 | 7,481,175 | 8,937,674 | 7,343,849 | 5,596,385 | -15.9% |
| yq_linux_amd64 | 10,297,496 | 2,587,688 | 2,425,915 | 2,448,999 | 3,181,948 | 3,494,603 | 3,494,167 | 3,265,636 | 3,958,234 | 3,723,614 | 2,773,523 | -18.7% |
| libonnxruntime.1.20.1.dylib | 25,477,864 | 3,233,401 | 2,988,605 | 3,335,220 | 4,219,536 | 4,902,267 | 4,885,909 | 4,431,757 | 6,341,019 | 5,481,022 | 3,893,134 | -23.4% |
| cmake.exe | 12,077,008 | 2,854,602 | 2,620,110 | 2,693,053 | 3,725,540 | 3,984,287 | 3,983,808 | 3,782,925 | 4,668,829 | 3,460,959 | 3,157,367 | -23.4% |
| wabt-1.0.36.tar | 23,367,680 | 2,144,910 | 1,896,454 | 1,255,428 | 1,701,392 | 2,208,200 | 1,905,335 | 1,787,092 | 4,366,616 | 2,679,660 | 1,618,089 | +26.1% |
| ffmpeg-core.wasm | 32,129,114 | 6,260,221 | 5,907,904 | 5,382,788 | 6,945,536 | 7,786,795 | 7,729,548 | 7,160,955 | 9,547,256 | 8,456,189 | 6,236,906 | -9.9% |
| editor.main.js | 3,766,654 | 574,581 | 538,389 | 498,452 | 744,668 | 770,852 | 770,728 | 735,381 | 813,112 | 694,432 | 553,250 | -21.9% |
| 2015-01-01-15.json | 26,129,991 | 1,603,083 | 1,504,631 | 1,262,457 | 1,999,736 | 2,178,429 | 2,088,746 | 1,923,854 | 2,884,433 | 2,033,853 | 1,501,254 | -16.7% |
| covid19-confirmed-us.csv | 17,801,222 | 2,251,214 | 2,010,134 | 1,860,526 | 2,735,496 | 3,146,858 | 3,143,576 | 2,718,070 | 4,011,607 | 2,576,011 | 2,060,593 | -17.2% |
| HealthApp.log | 23,529,930 | 631,859 | 691,296 | 465,170 | 1,238,772 | 1,435,078 | 1,434,822 | 1,311,594 | 1,699,448 | 1,432,015 | 799,227 | -49.0% |
| osm-hour-070000.osc | 29,662,261 | 873,308 | 846,259 | 763,668 | 1,227,468 | 1,427,344 | 1,412,878 | 1,342,923 | 1,968,998 | 1,605,224 | 932,006 | -28.9% |
| world.sqlite3 | 19,685,376 | 3,229,861 | 2,835,453 | 2,493,230 | 4,142,896 | 5,067,075 | 5,048,164 | 4,388,996 | 4,959,546 | 4,350,763 | 3,090,474 | -22.0% |
| emacs-devel-2020-10.mbox | 11,796,919 | 2,793,342 | 2,708,290 | 2,521,443 | 2,889,376 | 2,945,436 | 2,937,587 | 2,811,007 | 3,430,982 | 2,944,602 | 2,682,230 | -0.6% |
| globalvoices-ar.txt | 15,150,908 | 2,865,996 | 2,831,676 | 2,427,851 | 3,106,740 | 3,166,176 | 3,150,602 | 3,126,651 | 3,166,901 | 2,659,055 | 2,586,052 | -7.7% |
| i1040gi-2022.pdf | 4,277,211 | 3,942,845 | 3,911,649 | 3,670,007 | 3,765,940 | 3,773,579 | 3,773,536 | 3,748,366 | 3,870,781 | 3,816,024 | 3,710,392 | +5.2% |
| NotoSansCJKjp-Regular.otf | 16,467,736 | 10,258,134 | 9,511,654 | 8,771,514 | 10,731,660 | 12,035,433 | 11,921,716 | 11,158,286 | 12,946,164 | 11,892,141 | 10,207,951 | -4.4% |
| saccharomyces-cerevisiae-R64.fa | 12,360,704 | 2,993,756 | 2,999,464 | 2,915,097 | 3,240,952 | 3,305,995 | 3,305,021 | 3,251,619 | 3,533,967 | 3,253,289 | 2,945,530 | -7.6% |
| sub-01_T1w.nii | 11,796,832 | 3,773,723 | 3,751,139 | 3,593,607 | 4,393,084 | 4,859,821 | 4,859,823 | 4,510,258 | 4,112,327 | 3,958,023 | 3,794,688 | -8.2% |
| N46E008.hgt | 25,934,402 | 6,635,908 | 6,528,115 | 5,624,240 | 10,202,012 | 12,142,102 | 11,982,756 | 11,125,048 | 8,299,125 | 7,897,425 | 6,954,911 | -20.0% |
| heic0515a.tif | 30,692,506 | 29,405,046 | 29,232,677 | 28,916,212 | 29,930,628 | 29,981,189 | 29,971,170 | 29,196,424 | 30,286,867 | 29,657,547 | 28,794,520 | +0.7% |
| armadillo.obj | 4,634,780 | 1,086,319 | 1,511,815 | 1,026,789 | 1,381,384 | 1,413,297 | 1,413,298 | 1,386,957 | 1,357,845 | 1,377,915 | 1,096,455 | -20.0% |
| bert-tiny.bin | 17,756,393 | 14,949,933 | 14,883,933 | 14,655,384 | 16,308,280 | 16,415,463 | 16,415,328 | 16,256,767 | 16,850,108 | 16,295,361 | 14,735,817 | -8.0% |
| alpine-minirootfs-3.21.0.tar | 8,130,560 | 2,397,973 | 2,281,853 | 2,287,762 | 2,857,276 | 3,026,093 | 3,026,183 | 2,888,555 | 3,485,292 | 3,183,332 | 2,483,214 | -16.1% |
| smallFlows.pcap | 9,444,731 | 5,313,068 | 5,273,732 | 4,537,351 | 4,692,060 | 4,717,427 | 4,716,399 | 4,639,782 | 5,605,359 | 4,868,510 | 4,671,987 | +14.5% |
| Piano.ff.C4.aiff | 6,353,718 | 1,045,511 | 1,028,439 | 743,828 | 1,344,560 | 1,723,746 | 1,723,740 | 1,570,295 | 1,389,114 | 1,343,227 | 1,030,293 | -22.2% |
| sintel_trailer-480p.mp4 | 4,372,373 | 4,343,746 | 4,343,374 | 4,310,227 | 4,341,020 | 4,342,417 | 4,342,415 | 4,322,967 | 4,357,929 | 4,393,912 | 4,314,347 | +0.5% |
| **Total** | 451,304,289 | 124,262,194 | 121,013,090 | 113,667,461 | 138,438,364 | 147,992,983 | 146,983,081 | 140,323,340 | 156,849,533 | 141,377,954 | 122,220,595 | -10.2% |

| Method | Archive bytes | Against `xz -9e` | Mean of files | Smaller than `xz -9e` | Archive MB/s | Restore MB/s | Archive MiB | Restore MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| soul-fast-1 | 124,262,194 | -10.2% | -13.4% | 22 of 26 | 11.14 | 11.18 | 80 | 56 |
| soul-fast-2 | 121,013,090 | -12.6% | -15.6% | 21 of 26 | 4.66 | 4.74 | 118 | 89 |
| soul-cm-4 | 113,667,461 | -17.9% | -24.2% | 26 of 26 | 0.26 | 0.33 | 249 | 226 |
| xz-9e | 138,438,364 |  |  |  | 2.91 | 86.38 | 479 | 48 |
| zstd-19 | 147,992,983 | +6.9% | +9.5% | 0 of 26 | 3.90 | 819.96 | 93 | 13 |
| zstd-22-long | 146,983,081 | +6.2% | +8.3% | 0 of 26 | 2.93 | 813.45 | 681 | 50 |
| brotli-11-lw24 | 140,323,340 | +1.4% | +2.4% | 9 of 26 | 0.42 | 161.87 | 262 | 30 |
| bzip2-9 | 156,849,533 | +13.3% | +23.4% | 3 of 26 | 18.68 | 51.02 | 8 | 5 |
| 7z-ppmd | 141,377,954 | +2.1% | +5.4% | 11 of 26 | 7.91 | 7.11 | 200 | 200 |
| zpaq-m5 | 122,220,595 | -11.7% | -15.1% | 26 of 26 | 0.31 | 0.31 | 840 | 885 |

The speeds of the quick methods come from [three runs of each file](heldout-everyday-v1.timing.macos-arm64.json)
on mains power, all methods in turn, at a load average of 6 to 48. The fastest run
of each file counts, as the protocol says. Each of the three complete runs also stayed
above 10 MB/s for restoring at level 1 (10.2, 10.9 and 10.3). Four single files restored
more slowly, at 8.4 to 9.1 MB/s: the font, the neural weights, `yq_linux_amd64` and the
picture. Without the video and the PDF, which are mostly copied, the speed is 11.0 MB/s.

`soul-cm-4`, `brotli` and `zpaq` ran once, during the scored evaluation, partly on
battery power and at load averages up to 255. Their speeds are therefore too low: on
Silesia version 2 reached 0.41 MB/s to archive and 0.53 MB/s to restore.

Conditions matter for all of them. In the scored run, with a load average of up to 292,
level 1 restored at 7.3 MB/s, and in a [repeat on battery power](heldout-everyday-v1.timing-battery.macos-arm64.json)
at 6.4 MB/s. Spot checks found clock rates between 1.8 and 3.9 GHz, depending on the
other work and the power supply.

The memory of the two fast rows is that of the scored build. A later correction, described
under [Memory](#memory), lowered it to 42 / 40 MiB at level 1 and 80 / 70 MiB at level 2.

**Where it wins.** Level 1 is 10.2% smaller than `xz -9e` in total and smaller on 22 of
26 files, by up to 49% on a log. Against the best general-purpose command chosen for
each file (135,176,595 bytes together) it is 8.1% smaller. Level 2 is 12.6% and 10.5%
smaller, and its total is below that of `zpaq -m5`.

That is about half the margin of the development files. Part of the difference is the
mix: four files that `xz` shrinks by less than a fifth (a picture, neural weights, a PDF
and a video) make up 42% of the archive bytes. Without them the margin over `xz` is
14.8% at level 1 and 18.4% at level 2. This split was made after scoring.

**Where level 1 loses to a general-purpose command.**

- `wabt-1.0.36.tar`, 26.1% larger than `xz`. It holds related programs whose code
  repeats across more than one 8 MiB frame, and was put in the set as a case against
  this design. With independent blocks of 8 MiB, `xz` needs 2,317,560 bytes, more than
  level 1.
- `smallFlows.pcap`, 13.2% larger than `xz`, and `i1040gi-2022.pdf`, 4.7% larger. The
  encoder copies chunks whose byte frequencies look random. That test does not see
  repeated downloads in the network capture, nor the small structured parts between the
  compressed streams of the PDF. **This is a flaw of the encoder, not of the format.** A
  private build that never copies such chunks gave 4,745,723 and 3,791,242 bytes, about
  1% above `xz`. This is a diagnosis after scoring. The tables show the frozen build.
- `heic0515a.tif`, 0.7% larger than `brotli`, and `sintel_trailer-480p.mp4`, 0.5%. Both
  hardly compress with any method.

**Level 2 is not always better than level 1.** It is 39.2% larger on `armadillo.obj`, a
3D model in text form, and there also 9.4% larger than `xz`. It is 9.4% larger than
level 1 on `HealthApp.log` and 0.2% on the yeast genome. A likely reason is that its sets
of contexts were searched harder on the development files, which hold neither meshes in
text form nor logs. The smaller archive of the two levels for every
file would give 120,522,449 bytes, 12.9% less than `xz`.

**Version 2 stays the smallest.** `--method cm` needs 8.5% fewer bytes than level 1 and
is smaller than every general-purpose command on all 26 files. The fast method wins only
on programs, where version 2 has no branch transform: level 1 on one file, level 2 on
four.

## Speed

| Input | Threads | Method | Archive bytes | Archive MB/s | Restore MB/s |
| --- | ---: | --- | ---: | ---: | ---: |
| 26 files | 1 | soul-fast-1 | 124,262,194 | 11.1 | 11.2 |
| 26 files | 1 | soul-fast-2 | 121,013,090 | 4.7 | 4.7 |
| 26 files | 1 | xz-9e | 138,438,364 | 2.9 | 86.4 |
| 26 files | 1 | zstd-19 | 147,992,983 | 3.9 | 820.0 |
| 26 files | 4 | soul-fast-1 | 124,262,194 | 21.6 | 21.4 |
| 26 files | 4 | soul-fast-2 | 121,013,090 | 7.8 | 8.2 |
| 26 files | 4 | xz-9e | 138,438,572 | 2.7 | 90.6 |
| 26 files | 4 | zstd-19 | 147,942,637 | 3.9 | 777.6 |
| 26 files | 10 | soul-fast-1 | 124,262,194 | 22.0 | 21.5 |
| 26 files | 10 | soul-fast-2 | 121,013,090 | 8.7 | 8.8 |
| 26 files | 10 | xz-9e | 138,438,572 | 2.7 | 90.5 |
| 26 files | 10 | zstd-19 | 147,942,637 | 3.8 | 763.8 |
| One joined file | 1 | soul-fast-1 | 124,815,767 | 11.0 | 11.0 |
| One joined file | 1 | soul-fast-2 | 121,370,408 | 3.8 | 4.3 |
| One joined file | 4 | soul-fast-1 | 124,815,767 | 35.9 | 35.8 |
| One joined file | 4 | soul-fast-2 | 121,370,408 | 12.5 | 12.1 |
| One joined file | 10 | soul-fast-1 | 124,815,767 | 58.3 | 51.8 |
| One joined file | 10 | soul-fast-2 | 121,370,408 | 21.6 | 25.3 |
| One joined file | 10 | xz-9e | 138,388,000 | 4.4 | 170.3 |
| One joined file | 10 | zstd-19 | 147,958,140 | 14.4 | 1089.1 |
| One joined file | 14 | soul-fast-1 | 124,815,767 | 62.9 | 55.1 |
| One joined file | 14 | soul-fast-2 | 121,370,408 | 27.2 | 25.8 |

Archives do not depend on the number of threads. A file gains only as many threads as it
has frames of 8 MiB: on files of 4 to 48 MB four threads doubled the speed, and ten added
nothing. [One file of 451 MB](joined-everyday-v1.json), all 26 joined, ran 3.3 times as
fast with four threads and about 5 times with ten, on a computer that was busy with other
work (load average 16 to 109). `xz` and `zstd -19` gained from more threads only on the
joined file.

Other processors, measured on hosted virtual machines with the first 32 MiB of the
Rust compiler library of each platform (three runs in all, so rough):

| Processor | Logical processors | Threads | Level 1 archive / restore MB/s | Level 2 archive / restore MB/s |
| --- | ---: | ---: | ---: | ---: |
| Apple M2 Pro, macOS | 5 | 1 | 7.6 to 9.5 / 7.0 to 8.8 | 2.8 to 4.5 / 3.0 to 4.4 |
| Apple M2 Pro, macOS | 5 | 5 | 26.6 to 30.8 / 25.5 to 29.0 | 8.1 to 11.3 / 8.2 to 11.5 |
| AMD EPYC 7763, Linux | 2 | 1 | 3.2 to 3.7 / 3.2 | 1.2 to 1.4 / 1.3 to 1.5 |
| AMD EPYC 7763, Linux | 2 | 2 | 3.3 to 4.3 / 3.8 to 4.6 | 1.4 to 1.6 / 1.6 to 1.8 |
| AMD EPYC 9V45, Linux, one run | 2 | 1 | 5.2 / 5.5 | 2.2 / 2.3 |
| AMD EPYC 9V45, Linux, one run | 2 | 2 | 7.6 / 7.4 | 2.3 / 2.8 |
| AMD EPYC 7763 or 9V74, Windows | 2 | 1 | 3.4 to 4.4 / 3.5 to 4.5 | 1.3 to 1.7 / 1.5 to 1.9 |
| AMD EPYC 7763 or 9V74, Windows | 2 | 2 | 4.1 to 4.8 / 3.9 to 5.5 | 1.6 to 1.9 / 1.7 to 2.2 |
| ARM64 server, Linux | 2 | 1 | 3.1 to 3.7 / 3.3 to 3.8 | 1.3 to 1.7 / 1.3 to 1.9 |
| ARM64 server, Linux | 2 | 2 | 6.1 to 7.0 / 6.1 to 7.1 | 2.3 to 3.2 / 2.3 to 3.4 |

**The 10 MB/s are shown for the M4 Pro only.** A virtual M2 Pro restored at 7.0 to
8.8 MB/s on one thread, and the hosted servers at 3.2 to 5.5 MB/s. x86-64 processors
without AVX2 use portable code, which took about 4.5 times the cycles of the fast path
on the M4 Pro.

### 10 MiB and 100 MiB, warm and cold

[`restore.py`](../context-mixing/restore.py) restores prefixes of the held-out files,
joined in manifest order, with one thread. Three warm runs follow a read of the archive,
and two cold runs use a disk image mounted afresh each time. The computer was busy in
both the [first run](restore-v1.macos-arm64.json) and the
[repeat](restore-v1.repeat.macos-arm64.json), and the repeat ran on battery power.

| Run | Input | Level | Archive bytes | Archive s | Warm restore s | Warm MB/s | Cold restore s | First output s | Peak restore MiB | Load |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| First | 10 MiB | 1 | 1,672,448 | 1.1 | 1.1–1.2 | 8.9 | 1.3 | 0.9–1.1 | 28 | 16–25 |
| First | 10 MiB | 2 | 1,611,192 | 2.8 | 2.9–3.0 | 3.6 | 6.1–6.6 | 2.2–5.5 | 66 | 25–31 |
| First | 100 MiB | 1 | 15,876,752 | 20.7 | 13.2–19.9 | 7.8 | 13.3–15.4 | 1.0–1.4 | 33 | 27–32 |
| First | 100 MiB | 2 | 14,850,355 | 38.4 | 37.0–44.2 | 2.5 | 44.4–46.7 | 2.8–4.0 | 69 | 40–92 |
| Repeat | 10 MiB | 1 | 1,672,448 | 1.2 | 1.1–1.2 | 8.8 | 1.0–1.4 | 0.8–1.2 | 27 | 18–19 |
| Repeat | 10 MiB | 2 | 1,611,192 | 2.2 | 2.5 | 4.2 | 2.4–2.7 | 1.9–2.2 | 65 | 19–25 |
| Repeat | 100 MiB | 1 | 15,876,752 | 10.7 | 10.0–11.7 | 10.4 | 10.1–11.1 | 0.8–1.2 | 35 | 25–29 |
| Repeat | 100 MiB | 2 | 14,850,355 | 26.8 | 32.4–39.4 | 3.1 | 36.5–50.2 | 2.1–3.8 | 67 | 31–101 |

Under these conditions level 1 is at the edge of 10 MB/s: 10.4 MB/s for 100 MiB in the
repeat, 7.8 in the first run, and 8.8 to 8.9 for 10 MiB. The first output waits for a
whole frame of 8 MiB, since a frame is checked before it is written. Starting the process
and verifying an empty archive takes 7 ms.

## Memory

| Input | Threads | Level 1 archive / restore MiB | Level 2 archive / restore MiB |
| --- | ---: | ---: | ---: |
| Largest peak of the 26 files | 1 | 42 / 40 | 80 / 70 |
| One joined file, 451 MB | 1 | 42 / 42 | 79 / 75 |
| One joined file, 451 MB | 4 | 146 / 143 | 298 / 291 |
| One joined file, 451 MB | 10 | 307 / 319 | 672 / 652 |

Each thread holds the tables of the model (13.5 or 51.5 MiB), one frame and its archive.
The peak depends on the number of frames in work and hardly on the size of the file.

The scored build did worse. Its buffers grew step by step, and the macOS allocator kept
what they left behind: archiving the joined file with one thread took between 89 and
336 MiB at level 1. Since then, every buffer is reserved once. The table shows the later
build, one run each.

## Development result

The model was designed, fitted and tuned on [these 50 files](../context-mixing/README.md),
so the numbers show fit, not generalisation. The held-out margin is about half as large.

| Method | Archive bytes | Against `xz -9e` |
| --- | ---: | ---: |
| `--method cm`, level 4 | 16,767,137 | -27.4% |
| `--method fast`, level 2 | 17,669,594 | -23.4% |
| `--method fast`, level 1 | 18,586,909 | -19.5% |
| `xz -9e` | 23,082,268 | |

The encoder chooses one of eight sets of contexts for each frame. The best single set
would be 5.5% worse on these files, and the quick choice loses at most 0.06% against
trying every set on the whole frame. Two of the eight sets at level 1 and three at level 2
were fitted on one or two files, so they may help little elsewhere.

## Limits

- Repeats farther apart than a frame of 8 MiB are not found, and neither are repeats of
  chunks that were copied as noise.
- Files below 8 MiB use one thread. The choice of the contexts costs as much as coding
  about 400 KB, which slows down small files: about 45% more time for 900 KB.
- Data that hardly compresses is about a quarter slower to restore, unless it passes for
  noise and is copied.
- Restoring costs as much time and memory as archiving. `xz` and `zstd` restore many
  times faster.
- One Apple computer was measured in detail. The tests compare archive digests on
  every hosted platform. 682,647 damaged archives, and another 234,011 with the final
  code, were refused or restored exactly, without a panic.

## What did not help

All of this was measured on development files only.

- **More memory for level 1:** twice the slots save 0.8% and cost about 10% of the
  speed. **More memory for level 2:** twice the slots save another 0.6% and need far
  more than 100 MiB for each thread.
- **Searching better contexts for level 1** gained 0.1% for each set and was stopped.
  For level 2 a final tuning of its evidence codes gained 0.2%.
- **Smaller frames** would use more cores on small files, but frames of 1 MiB cost
  about 4% of the size, measured with an earlier design.
- **Coding two frames alternately on one thread** did not raise the speed.
- Leaving out bytes that a failed long match had predicted, skipping the learning when
  the model is certain, other ways to select the weights, and re-fitted evidence for
  matches: no gain, or less than their cost.

The [note on the prototype](prototype.md) shows the trade-off between size and speed
that led to this design.

## Reproduce

The files are not stored in this repository. `fetch` downloads them from the
addresses in the manifest, and every command refuses files with other digests.
`measure.py` needs macOS and the compared programs. `--methods` limits the run to some of
them, for example `--methods soul-fast-1 xz-9e`. Version 0.3.1 writes the same archives as
the scored build.

```sh
cargo build --release --locked
python3 benchmarks/fast-model/measure.py fetch \
  benchmarks/fast-model/heldout-everyday-v1.json CORPUS_DIR
python3 benchmarks/fast-model/measure.py run target/release/soul-compress \
  benchmarks/fast-model/heldout-everyday-v1.json CORPUS_DIR result.json \
  --source-commit 0.3.1 --repeats 3 --zpaq ZPAQ
python3 benchmarks/fast-model/measure.py table result.json
```
