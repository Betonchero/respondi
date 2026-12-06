# Media inputs

OpenResponses defines three media content parts. The schema has no audio part,
so the front door accepts no audio and rejects any part whose `type` it does not
know.

| Part | Fields | Notes |
|---|---|---|
| `input_image` | `image_url`, `detail` | URL or `data:` URL |
| `input_file` | `filename`, `file_data`, `file_url` | Base64 payload or URL |
| `input_video` | `video_url` | URL or `data:` URL |

The gateway does not fetch media. A URL is forwarded to the provider, which
resolves it; an inline payload is encoded into the upstream request. The scheme
and SSRF checks below protect the provider from a URL the gateway would
otherwise pass through; they do not describe a local fetch.

## Adapter matrix

| Adapter | `input_image` | `input_file` | `input_video` |
|---|---|---|---|
| `openai-chat` | yes, `image_url` | rejected `invalid_request` | rejected `invalid_request` |
| `openai-responses` | yes | `file_data` only; file URLs rejected | rejected |
| `anthropic-messages` | yes, image block | yes, document block (PDF and text types) | rejected |
| `gemini-interactions` | yes | yes, document part | yes, video part |

An adapter that cannot represent a part fails the request before the upstream
call with `400 invalid_request`. This keeps unsupported media explicit instead
of silently dropping it.

## Limits

| Check | Behaviour |
|---|---|
| Body size | `server.max_body_bytes` (default 16 MiB) caps the request. |
| Inline store size | `server.store_max_inline_media_bytes` (default 4 KiB) when storing. |
| Count | `server.max_media_parts` (default 16); `0` disables the check. |
| MIME by magic | `data:` payloads and known file extensions are sniffed (PNG, JPEG, GIF, WEBP, PDF); a declared type that contradicts the bytes is rejected. |
| Scheme | `http`, `https`, `data:`, and `gs://` only. |
| SSRF | `localhost`, `.localhost`, `.local`, loopback, private, link-local, broadcast, documentation, unspecified, carrier-grade NAT, and IPv6 unique-local addresses are rejected. |

MIME sniffing is best effort. Unknown signatures pass so a provider-specific
format is not blocked by the gateway; the declared type and the payload are only
compared when both are known.

`gs://` is accepted because Gemini uses Cloud Storage objects. The gateway never
resolves it.

## Store safety

`store: true` writes the resolved input and output items to `redb`. The
database is plaintext local storage, so an inline payload would be copied into
it whole. To keep that from happening before a blob backend exists:

- An inline `data:` URL or `file_data` payload larger than
  `server.store_max_inline_media_bytes` (default `4096`) is rejected with
  `400 invalid_request` when `store: true`.
- Non-inline URLs (`http`, `https`, and `gs://`) are allowed.
- Inline media still works unchanged with `store: false` (or an omitted
  `store`), and small inline payloads remain storable.

The guard lives in `crates/server/src/media.rs` and runs on the resolved IR
input in both the HTTP and WebSocket transports, before the upstream call.

## Blob store decision

A content-addressed filesystem store under `/data/blobs` was evaluated:

- SHA-256 name for each decoded payload, deduplicating identical files.
- `BlobRef { sha256, bytes, mime }` in the stored turn instead of base64.
- Refcount or mark-and-sweep GC driven by the turn index.

It is not implemented. It would add a second on-disk format, a GC policy that
must survive crashes, and a migration path for existing turns, while the
reference-only path covers the common case. No `/v1/files` endpoint exists; an
HTTP file-upload API only makes sense once the blob store exists.

Deferred possibilities:

- Reference-only PDF and video: a client sends an HTTPS URL or a provider file
  id, and the adapter forwards it. This needs no gateway storage and is already
  the supported shape for `openai-responses`, `anthropic-messages`, and
  `gemini-interactions`.
- Full audio, video, and blob-backed media, including `/data/blobs`, `BlobRef`,
  `/v1/files`, and GC.

Until then, large inline media with `store: true` remains an explicit
`invalid_request` rather than an accidental database write.
