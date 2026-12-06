#!/bin/sh
# Build the web client that the desktop bundle embeds.
# The path is resolved from this file so the hook does not depend on the
# process working directory.
set -eu
cd "$(dirname "$0")/../../.."
exec pnpm --dir apps/web build
