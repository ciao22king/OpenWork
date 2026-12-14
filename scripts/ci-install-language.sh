#!/bin/sh
# Install the tool for one language when it is missing. CI calls this before
# scripts/ci-language.sh, so the language job that fails names the language.
#
# Usage: scripts/ci-install-language.sh <language>
set -eu

NAME=${1:-}
if [ -z "$NAME" ]; then
  echo "usage: scripts/ci-install-language.sh <language>" >&2
  exit 2
fi

need() {
  command -v "$1" >/dev/null 2>&1
}

install_apt() {
  sudo apt-get update -qq
  sudo apt-get install -y --no-install-recommends "$@"
}

case $NAME in
  python)
    need python3 || install_apt python3
    ;;
  javascript)
    need node || install_apt nodejs
    ;;
  typescript)
    need node || install_apt nodejs
    need tsc || sudo npm install -g typescript
    ;;
  ruby)
    need ruby || install_apt ruby
    ;;
  perl)
    need perl || install_apt perl
    ;;
  php)
    need php || install_apt php-cli
    ;;
  java)
    need javac || install_apt default-jdk-headless
    ;;
  csharp)
    need dotnet || install_apt dotnet-sdk-8.0
    ;;
  go)
    need go || install_apt golang-go
    ;;
  c)
    need cc || install_apt gcc
    ;;
  cpp)
    need c++ || install_apt g++
    ;;
  rust)
    need cargo || install_apt cargo
    ;;
  lua)
    need lua || need lua5.4 || install_apt lua5.4
    ;;
  r)
    need Rscript || install_apt r-base-core
    ;;
  elixir)
    need elixir || install_apt elixir
    ;;
  shell)
    need bash || install_apt bash
    ;;
  swift)
    need swift || {
      echo "swift is not installed here; the swift job installs it" >&2
      exit 1
    }
    ;;
  dart | kotlin)
    echo "$NAME is installed by the sdks job" >&2
    exit 1
    ;;
  *)
    echo "unknown language `$NAME`" >&2
    exit 2
    ;;
esac

echo "tool for $NAME: $(command -v "$NAME" 2>/dev/null || echo installed)"
