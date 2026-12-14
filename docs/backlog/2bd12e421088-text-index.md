# #2bd12e421088 — Text index

- **Kind**: undecided
- **Status**: open
- **Origin**: `docs/database.md`
- **Depends on**: #cc11059e7ad9 (retention and compaction)
- **Blocks**: full-text search over strings

## Question

Full-text search over string values as an inverted index: in this model, AVET over tokens (tokenize the value, index `(entity, token)` postings). Open sub-questions: tokenization rules; whether relevance ranking (BM25/tf-idf) is in scope or plain term→entity lookup suffices; and update cost (re-indexing on every write of a text attr). Datomic never shipped native full-text, so there is no canonical design to copy.
