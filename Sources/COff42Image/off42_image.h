#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// The receiver copies the encoded bytes before returning. All pointers are borrowed for this call.
bool off42_encode_webp(const uint8_t *png, size_t length, const uint8_t *profile,
                       size_t profile_length, void *context,
                       void (*receive)(void *, const uint8_t *, size_t));

// Image provenance (AI generation, C2PA Content Credentials, IPTC/XMP, generator text, EXIF) of an encoded image.
// Calls `receive` once with UTF-8 JSON (not NUL-terminated): verdict, source, digitalSourceType, generator,
// organisation, signer, issuer, model, when, title, actions[], ingredients, prompt, negativePrompt, seed, sampler,
// signature ("none", "valid", "invalid", "unverified"), signatureDetail, fields[{group, key, label, value}].
// Returns false only for invalid arguments. The receiver copies the bytes before returning.
bool off42_image_provenance(const uint8_t *bytes, size_t length, void *context,
                            void (*receive)(void *, const uint8_t *, size_t));

// Carries the provenance of the opened file `source` into `output`, a new encoding of the same picture.
// `edited` false with the same container (JPEG, PNG, WebP) returns `source` itself, keeping Content Credentials;
// otherwise adds XMP with the IPTC digital source type (AI content becomes compositeWithTrainedAlgorithmicMedia after
// an edit), the original generator, history and prompt; PNG to PNG keeps generator text. C2PA is never copied into a
// re-encoded file. Calls `receive` once with the bytes. Returns false for invalid arguments or a damaged output.
bool off42_carry_provenance(const uint8_t *source, size_t source_length, const uint8_t *output,
                            size_t output_length, bool edited, void *context,
                            void (*receive)(void *, const uint8_t *, size_t));

// Removes all metadata (EXIF except orientation, XMP, IPTC, C2PA, comments, PNG text) from a JPEG, PNG or WebP without
// re-encoding; ICC profiles stay. `flags` (may be NULL) receives bit 0 = removed anything, bit 1 = provenance removed,
// bit 2 = an AI label removed (tell the user). Calls `receive` once with the bytes; false for other formats.
bool off42_remove_metadata(const uint8_t *bytes, size_t length, uint32_t *flags, void *context,
                           void (*receive)(void *, const uint8_t *, size_t));

// Parses SRT, WebVTT, or ASS/SSA subtitle bytes (UTF-8, UTF-16, or Windows-1251) into UTF-8 JSON.
bool off42_parse_subtitles(const uint8_t *bytes, size_t length, void *context,
                           void (*receive)(void *, const uint8_t *, size_t));

// Validates a VideoEditPlan JSON against duration_ms and returns {"valid","canStreamCopy","outputDurationMs"}.
bool off42_video_plan_check(const uint8_t *json, size_t length, uint64_t duration_ms, void *context,
                            void (*receive)(void *, const uint8_t *, size_t));
