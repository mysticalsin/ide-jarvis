# Stage 2 gap: local screenshot attach

An operator can attach a PNG, JPEG, GIF, or WebP from their machine to a card.

- `POST /v1/cards/{id}/screenshots` stores the bytes under `<data>/screenshots/<card>/<artifact>` and appends `screenshot_attached`.
- The event is the pointer (`artifact_id`, `name`, `media_type`, `bytes`, `sha256`, `source`). The image bytes are not in the log.
- The board lists the pointer and does not move the lane. Learned and Dropped reject the event. A file that is not an image is refused and stored nowhere.
- `source` `local` is a file the operator attached. `source` `mock` is a stand-in that was not captured from a screen. The UI prints MOCK on that attachment.
- This route does not capture the screen.

This note is the gap. It is not a Stage 1 story pass.
