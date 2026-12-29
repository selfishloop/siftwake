#ifndef SIFTWAKE_CAPI_H
#define SIFTWAKE_CAPI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(_WIN32)
#define SW_CALL __cdecl
#else
#define SW_CALL
#endif

enum sw_status {
    SW_OK = 0,
    SW_INVALID_HANDLE = -1,
    SW_INVALID_ARG = -2,
    SW_INVALID_UTF8 = -3,
    SW_BUFFER_TOO_SMALL = -4,
    SW_TERM_TOO_SHORT = -5,
    SW_REBUILD_REQUIRED = -6,
    SW_NOT_READY = -7,
    SW_NOT_FOUND = -8,
    SW_IO_ERROR = -9,
    SW_CANCELLED = -10,
    SW_PANIC = -11,
    SW_CLOSED = -12,
    SW_LOCKED = -13,
    SW_POISONED = -14,
    SW_LIMIT_EXCEEDED = -15,
    /* The folder holds a storage format newer than this library reads.
       Nothing was changed: open it with a newer library. ABI version 3. */
    SW_FORMAT_TOO_NEW = -16,
    /* A document or source file does not match its checksum. Only this call
       failed: the session goes on. ABI version 5. */
    SW_DATA_DAMAGED = -17
};

enum sw_total_kind { SW_EXACT = 0, SW_AT_LEAST = 1 };
enum sw_tick_state { SW_IDLE = 0, SW_PROGRESSED = 1, SW_PENDING = 2 };
/*
 * Search flags. Matching: substring when neither SW_MATCH bit is set (terms of
 * three or more characters), word start or whole word otherwise (any length).
 * Order: ascending document ID when no SW_ORDER bit is set, otherwise mtime or
 * relevance with ties by document ID. Two matching bits, two order bits or an
 * unknown bit return SW_INVALID_ARG. Added in ABI version 2.
 * SW_ORDER_RELEVANCE (ABI version 7): best matches first. Rare terms, frequent
 *   use in a document, short documents and titles count more, and a whole word
 *   more than a part of one. The hits' score field stays 0.
 */
enum sw_search_flags {
    SW_CONTENT_ONLY = 1,
    SW_MATCH_PREFIX = 1 << 1,
    SW_MATCH_WORD = 1 << 2,
    SW_ORDER_MTIME_DESC = 1 << 3,
    SW_ORDER_MTIME_ASC = 1 << 4,
    SW_ORDER_RELEVANCE = 1 << 5
};
/*
 * SW_OPEN_DIRECT_COMMITS: every commit writes its own index files before it
 *   returns. Without it small commits are appended to one synced log and
 *   indexed later: just as durable, several times faster.
 * SW_OPEN_STORE_TITLES: writes store the title, and searches match it like the
 *   text; SW_CONTENT_ONLY is then SW_INVALID_ARG. Documents written without
 *   the flag keep an empty title until they are written again.
 * SW_OPEN_NO_LARGE_MERGES: ticks do not merge full files (about 100,000
 *   documents or 64 MiB each) into larger ones by themselves. Without it they
 *   do once eight have come together: searches visit fewer files, each
 *   document is written about once more, and the merge needs free space for a
 *   second copy of its files; without that space they stay. ABI version 9.
 */
enum sw_open_flags {
    SW_OPEN_DIRECT_COMMITS = 1,
    SW_OPEN_STORE_TITLES = 1 << 1,
    SW_OPEN_NO_LARGE_MERGES = 1 << 2
};
typedef struct sw_open_options_v1 {
    uint32_t struct_size;
    uint32_t flags;
} sw_open_options_v1;
/*
 * Filters of sw_content_search_with, for the mtime and size of upsert. Both
 * ends count. A size above INT64_MAX is in no range. ABI version 11.
 */
enum sw_search_filters {
    SW_FILTER_MTIME = 1,
    SW_FILTER_SIZE = 1 << 1
};
/* Zero all fields, set struct_size, then what you need. ABI version 11. */
typedef struct sw_search_options_v1 {
    uint32_t struct_size;
    uint32_t flags;      /* enum sw_search_flags */
    uint32_t max;        /* as in sw_content_search */
    uint32_t timeout_ms; /* as in sw_content_search */
    uint32_t filters;    /* enum sw_search_filters; without a bit its fields are not read */
    uint32_t reserved;   /* 0 */
    int64_t min_mtime;
    int64_t max_mtime;
    uint64_t min_size;
    uint64_t max_size;
} sw_search_options_v1;
enum sw_revision_state {
    SW_REVISION_IDLE = 0,
    SW_REVISION_RUNNING = 1,
    SW_REVISION_READY = 2,
    SW_REVISION_CLEANUP = 3
};
enum sw_stat_mask {
    SW_STAT_DOCUMENT_COUNT = 1 << 0,
    SW_STAT_SEQUENCE = 1 << 1,
    SW_STAT_GENERATION = 1 << 2,
    SW_STAT_RUN_COUNT = 1 << 3,
    SW_STAT_ACTIVE_WAL_BYTES = 1 << 4,
    SW_STAT_RETAINED_BYTES = 1 << 5,
    SW_STAT_LIVE_PAYLOAD_BYTES = 1 << 6,
    SW_STAT_LIVE_DISK_BYTES = 1 << 7,
    SW_STAT_PINNED_RETIRED_BYTES = 1 << 8,
    SW_STAT_REVISION_STATE = 1 << 9,
    SW_STAT_PENDING_REVISION_JOBS = 1 << 10,
    SW_STAT_CLEANUP_PENDING = 1 << 11,
    /* ABI version 4. */
    SW_STAT_DAMAGED_INDEX_RUNS = 1 << 12
};
/*
 * Host warnings, from sw_content_next_warning. ABI version 4.
 * SW_WARNING_INDEX_DAMAGED: a search index (derived cache) was found damaged.
 *   Results stay correct, but searches of the affected runs scan documents
 *   and may be much slower until tick rebuilds the index.
 * SW_WARNING_INDEX_REPAIRED: every damaged index is rebuilt.
 * SW_WARNING_CHECK_FOUND_DAMAGE: a check (sw_content_check_start) ended with
 *   findings, see sw_content_check_status. ABI version 5.
 * SW_WARNING_MAINTENANCE_LIMITED: maintenance found damaged source files and
 *   leaves them as they are; everything else goes on. ABI version 5.
 * SW_WARNING_DOCUMENT_SKIPPED: a read found documents whose stored bytes are
 *   damaged. Searches leave them out of hits and totals and go on with every
 *   other document. Upsert them again; sw_content_check_start names them.
 *   Queued again when there are more. ABI version 6; before, such a search
 *   failed with SW_DATA_DAMAGED.
 */
enum sw_warning {
    SW_WARNING_NONE = 0,
    SW_WARNING_INDEX_DAMAGED = 1,
    SW_WARNING_INDEX_REPAIRED = 2,
    SW_WARNING_CHECK_FOUND_DAMAGE = 3,
    SW_WARNING_MAINTENANCE_LIMITED = 4,
    SW_WARNING_DOCUMENT_SKIPPED = 5
};
enum sw_check_state { SW_CHECK_NONE = 0, SW_CHECK_RUNNING = 1, SW_CHECK_FINISHED = 2 };

typedef uint64_t sw_content_handle;

typedef struct sw_content_hit_v1 {
    uint64_t doc_id;
    int32_t score;
    uint32_t position;
} sw_content_hit_v1;

typedef struct sw_content_stats_v1 {
    uint32_t struct_size;
    uint32_t reserved0;
    uint64_t valid_mask;
    uint64_t document_count;
    uint64_t sequence;
    uint64_t generation;
    uint64_t run_count;
    uint64_t active_wal_bytes;
    uint64_t retained_bytes;
    uint64_t live_payload_bytes;
    uint64_t live_disk_bytes;
    uint64_t pinned_retired_bytes;
    uint32_t revision_state;
    uint32_t pending_revision_jobs;
    uint32_t cleanup_pending;
    /* Runs with a damaged search index awaiting rebuild. ABI version 4. */
    uint32_t damaged_index_runs;
} sw_content_stats_v1;

/* ABI version 5. */
typedef struct sw_check_status_v1 {
    uint32_t struct_size;
    uint32_t state; /* enum sw_check_state */
    /* Of the source and index bytes present when the check began. */
    uint64_t checked_bytes;
    uint64_t total_bytes;
    /* Documents whose stored bytes are damaged; upsert them again. */
    uint64_t damaged_documents;
    /* Damaged versions already replaced or removed: nothing is lost. */
    uint64_t damaged_old_versions;
    /* Files that differ from their checksum. Nonzero without damaged
       documents: damage between them, the folder may not open again. */
    uint32_t damaged_sources;
    /* Damaged indexes, rebuilt by the next open. */
    uint32_t damaged_indexes;
} sw_check_status_v1;

/*
 * All callers own their buffers. Pointer ranges must be live, disjoint and
 * aligned for their element type until the call returns. Inputs must stay
 * initialized and immutable. A zero-length range may be NULL. Out parameters
 * are required. Discard output buffers on failure except required lengths.
 * UTF-8 lengths are bytes, without a trailing NUL. ID/hit capacities are
 * element counts. Handles are opaque integers, with 0 reserved.
 */
uint32_t SW_CALL sw_abi_version(void);
/*
 * Storage format: the newest one this library writes; it reads every earlier
 * one. 1: up to 0.3.1. 2: 0.3.2 on. 3: 0.4.1 on.
 * ABI version 3.
 */
uint32_t SW_CALL sw_format_version(void);
/*
 * Storage format of the index folder dir without opening or locking it, so a
 * folder another session holds open can be probed. *out_format is 0 when the
 * folder holds no index yet. SW_NOT_FOUND: the folder does not exist.
 * SW_FORMAT_TOO_NEW: a newer library wrote it. ABI version 3.
 */
int32_t SW_CALL sw_content_probe_format(const uint8_t *dir, uint32_t len, uint32_t *out_format);
int32_t SW_CALL sw_engine_version(uint8_t *buf, uint32_t cap, uint32_t *out_len);
int32_t SW_CALL sw_content_open(const uint8_t *dir, uint32_t len, sw_content_handle *out);
/*
 * sw_content_open with options; NULL means none, as sw_content_open does.
 * Set struct_size to sizeof(sw_open_options_v1). An unknown flag returns
 * SW_INVALID_ARG. The flags hold for this session only. ABI version 7.
 */
int32_t SW_CALL sw_content_open_with(const uint8_t *dir, uint32_t len,
    const sw_open_options_v1 *options, sw_content_handle *out);
int32_t SW_CALL sw_content_close(sw_content_handle h);
int32_t SW_CALL sw_content_upsert(sw_content_handle h, uint64_t id, const uint8_t *title,
    uint32_t title_len, int64_t mtime, uint64_t size, const uint8_t *text, uint32_t text_len);
int32_t SW_CALL sw_content_upsert_batch(sw_content_handle h, const uint8_t *bytes, uint32_t len,
    uint32_t *applied);
int32_t SW_CALL sw_content_remove(sw_content_handle h, uint64_t id);
int32_t SW_CALL sw_content_remove_batch(sw_content_handle h, const uint64_t *ids, uint32_t count);
int32_t SW_CALL sw_content_doc_stat(sw_content_handle h, uint64_t id, int64_t *mtime, uint64_t *size);
/*
 * A document as it is stored: buf gets the title and right after it the text,
 * neither with a NUL. SW_BUFFER_TOO_SMALL sets both lengths: retry with their
 * sum, again if the document was replaced meanwhile. The title is empty unless
 * it was written with SW_OPEN_STORE_TITLES. SW_DATA_DAMAGED: this document is
 * damaged, the session goes on. ABI version 10.
 */
int32_t SW_CALL sw_content_get(sw_content_handle h, uint64_t id, int64_t *mtime, uint64_t *size,
    uint8_t *buf, uint32_t cap, uint32_t *out_title_len, uint32_t *out_text_len);
int32_t SW_CALL sw_content_list_doc_ids(sw_content_handle h, uint64_t *buf, uint32_t cap,
    uint32_t *out_len);
/* max=0 selects 50. Valid explicit max 1..200. Timeout 0 is unlimited. */
int32_t SW_CALL sw_content_search(sw_content_handle h, const uint8_t *query, uint32_t query_len,
    uint32_t max, uint32_t flags, uint32_t timeout_ms, sw_content_hit_v1 *buf, uint32_t cap,
    uint32_t *out_count, uint32_t *out_total, uint32_t *out_total_kind);
/*
 * sw_content_search with options; NULL means none. With filters only documents
 * whose mtime and size are in range are found and counted. Set struct_size to
 * sizeof(sw_search_options_v1). An unknown filter, min above max or min_size
 * above INT64_MAX returns SW_INVALID_ARG. ABI version 11.
 */
int32_t SW_CALL sw_content_search_with(sw_content_handle h, const uint8_t *query,
    uint32_t query_len, const sw_search_options_v1 *options, sw_content_hit_v1 *buf, uint32_t cap,
    uint32_t *out_count, uint32_t *out_total, uint32_t *out_total_kind);
int32_t SW_CALL sw_content_flush(sw_content_handle h);
int32_t SW_CALL sw_content_tick(sw_content_handle h, uint32_t budget_ms, uint32_t *out_state);
/* ABI version 5. */
typedef struct sw_backup_report_v1 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t documents;
    uint64_t sequence; /* the commit the copy ends with */
    uint64_t bytes;
} sw_backup_report_v1;

typedef struct sw_recover_report_v1 {
    uint32_t struct_size;
    /* 1: the list of current files was damaged and every file found was used;
       documents removed or replaced shortly before can be back. */
    uint32_t publication_lost;
    uint64_t documents;      /* in the new folder */
    uint64_t lost_documents; /* damaged and not in the new folder */
    uint64_t bytes;
    /* Damaged places whose documents cannot be named for certain: lost IDs
       may be missing or wrong, and older versions can be back. */
    uint32_t unnamed_damage;
    uint32_t reserved;
} sw_recover_report_v1;

/*
 * Copy the index as it is now to `to`, a missing or empty folder outside of
 * the index, which then opens as an index of its own. Blocks its own thread
 * only: searches, writes and ticks go on. sw_content_close cancels it
 * (SW_CANCELLED). SW_DATA_DAMAGED: a source file is damaged, use
 * sw_content_recover. Unless it returns SW_OK, the folder is no backup.
 * Set out->struct_size to sizeof(sw_backup_report_v1). ABI version 5.
 */
int32_t SW_CALL sw_content_backup(sw_content_handle h, const uint8_t *to, uint32_t to_len,
    sw_backup_report_v1 *out);
/*
 * Write the sound documents of the damaged index `from` to `to`, a missing or
 * empty folder. `from` must be closed (SW_LOCKED), is not changed and need not
 * open. Up to cap IDs of lost documents go to `lost`; *out_len is how many
 * could be listed (at most 10,000), also above cap. Set out->struct_size to
 * sizeof(sw_recover_report_v1). Blocks until done. ABI version 5.
 */
int32_t SW_CALL sw_content_recover(const uint8_t *from, uint32_t from_len, const uint8_t *to,
    uint32_t to_len, sw_recover_report_v1 *out, uint64_t *lost, uint32_t cap, uint32_t *out_len);
/*
 * Merges all files of the index into as few as possible: one for up to about
 * a million documents and 1 GiB of stored text. Searches then visit fewer
 * files and use less memory. Returns at once; keep ticking until SW_IDLE.
 * Searches and writes go on. It rewrites the files and needs free space for a
 * second copy of them: call it after a large load or from time to time, not
 * after every commit. Closing the session gives the step under way up;
 * nothing is lost. ABI version 8.
 */
int32_t SW_CALL sw_content_merge_all(sw_content_handle h);
/*
 * Full check of every document and index on disk. Start begins (or restarts)
 * it and returns at once; each tick then reads a few MiB, before it starts new
 * merges, and reports SW_PROGRESSED or SW_PENDING until done. Searches and
 * writes go on. Findings never fail the session. ABI version 5.
 */
int32_t SW_CALL sw_content_check_start(sw_content_handle h);
/* Stops a running check and forgets its findings. */
int32_t SW_CALL sw_content_check_cancel(sw_content_handle h);
/* Set out->struct_size to sizeof(sw_check_status_v1) before each call. */
int32_t SW_CALL sw_content_check_status(sw_content_handle h, sw_check_status_v1 *out);
/*
 * IDs of the damaged documents found so far, at most 10,000. *out_len is the
 * number of IDs; SW_BUFFER_TOO_SMALL when it exceeds cap.
 */
int32_t SW_CALL sw_content_check_damaged(sw_content_handle h, uint64_t *buf, uint32_t cap,
    uint32_t *out_len);
/* Set out->struct_size to sizeof(sw_content_stats_v1) before each call. */
int32_t SW_CALL sw_content_stats(sw_content_handle h, sw_content_stats_v1 *out);
int32_t SW_CALL sw_content_stats_detailed(sw_content_handle h, sw_content_stats_v1 *out);
/*
 * Oldest pending host warning (enum sw_warning) and its UTF-8 message. With
 * none: SW_OK, *out_code SW_WARNING_NONE, *out_len 0. A message longer than
 * cap stays queued: SW_BUFFER_TOO_SMALL with *out_len its length. Search and
 * tick queue warnings; poll after them. ABI version 4.
 */
int32_t SW_CALL sw_content_next_warning(sw_content_handle h, uint32_t *out_code, uint8_t *buf,
    uint32_t cap, uint32_t *out_len);
/* Read on the same calling thread. Use h=0 for errors without a session. */
int32_t SW_CALL sw_content_last_error(sw_content_handle h, uint8_t *buf, uint32_t cap,
    uint32_t *out_len);

#ifdef __cplusplus
}
#endif
#endif
