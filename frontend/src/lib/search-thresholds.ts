/**
 * Semantic-search similarity floor, offered as 10%…90% in steps of 10.
 *
 * 30% is the default. Measured against the dev corpus with
 * `text-embedding-3-large` at 1536 dims: paraphrases of indexed text score
 * 0.32–0.63, while queries unrelated to the corpus peak at 0.06–0.19, so 30%
 * sits in that gap. The old 50% floor hid correct answers that landed just
 * under it — "which programming language is taught in the first semester"
 * scored 0.499, and "japan" → "McGraw Hill, Tokyo" scored 0.351.
 *
 * Keep in sync with `DEFAULT_THRESHOLD` in `src/routes/search.rs`.
 */
export const THRESHOLDS = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9] as const;

export const DEFAULT_THRESHOLD = 0.3;
