#!/usr/bin/env bash
find . -not -path '*/.*' -print | sed 's|[^/]*/|  |g'
