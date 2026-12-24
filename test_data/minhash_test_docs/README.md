# MinHash clustering test set

18 documents with a known answer. Settings assumed: **word shingles, w = 3, threshold t = 0.8, 256 minhashes as 16 bands × 16 rows**. Normalisation: lowercase, then words matched by `[\p{L}\p{M}\p{N}]+`.

`pairwise_jaccard.json` has the exact Jaccard, containment and LSH candidate probability for every pair with J ≥ 0.3. Use it to check your estimates.

## Expected clusters

| Cluster | Documents | What it tests |
|---|---|---|
| Lighthouse | 01, 02, 03, 04 | 02 differs only in formatting, so J = 1.0 after normalisation; 03 has 3 words changed (J 0.93); 04 has two paragraphs swapped (J 0.97) |
| Sourdough | 07, 08, 09 | 08 has one sentence appended (J 0.95); 09 has 3 typos (J 0.93) |
| Monsoon | 11, 12 | 12 adds a one-line header (J 0.98) |
| Chess chain | 13, 14, 15, 16 | Each step edits 3 more words. Neighbours are about 0.91, but 13 vs 16 is only 0.76. They form one cluster only because clustering is transitive. This is the chaining caveat. |

## Expected singletons (must NOT join a cluster)

| Doc | Why |
|---|---|
| 05_lighthouse_heavy_rewrite | 17 phrases rewritten; J 0.59 with 01 |
| 06_lighthouse_same_topic_different_text | Same topic, different wording; J ≈ 0 |
| 10_sourdough_first_half | First ~55% of 07: J 0.48 but containment 1.0. Not a resemblance match; useful later for containment |

## Expected skipped

| Doc | Why |
|---|---|
| 17_too_short | 6 shingles, below the minimum w(1+t)/(1−t) = 27 |
| 18_empty | 0 shingles |

## Checks worth asserting

1. Each cluster's member set matches exactly. Don't depend on cluster order or member order.
2. 05, 06 and 10 appear in no cluster.
3. 17 and 18 are in `skipped`, and every other document id still matches its own text (this catches the `zip` misalignment).
4. Estimated J for 01–02 is exactly 1.0; for the others it's within about ±0.06 of the value in the JSON (2–3 standard errors at 256 slots).
5. Run it 20 times, shuffling the input order each time. The clusters must not change.

Every true pair in a cluster has a candidate probability of at least 0.97 at 16 × 16, and most clusters have more than one path linking them, so a correct implementation should pass every run.
