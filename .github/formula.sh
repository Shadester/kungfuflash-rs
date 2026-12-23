#!/bin/sh
# Prints the Homebrew formula. usage: formula.sh VERSION DIR_WITH_ARCHIVES
set -eu
version=$1
dir=$2

asset() {
    file="kff-$1.tar.gz"
    sum=$( (command -v sha256sum >/dev/null && sha256sum "$dir/$file" || shasum -a 256 "$dir/$file") | cut -d' ' -f1)
    printf '      url "https://github.com/Shadester/kungfuflash-rs/releases/download/v%s/%s"\n' "$version" "$file"
    printf '      sha256 "%s"\n' "$sum"
}

cat <<RUBY
class Kff < Formula
  desc "Kung Fu Flash USB tools and C64 terminal"
  homepage "https://github.com/Shadester/kungfuflash-rs"
  license "Zlib"

  on_macos do
    on_arm do
$(asset aarch64-apple-darwin)
    end
    on_intel do
$(asset x86_64-apple-darwin)
    end
  end

  on_linux do
    on_arm do
$(asset aarch64-unknown-linux-gnu)
    end
    on_intel do
$(asset x86_64-unknown-linux-gnu)
    end
  end

  def install
    bin.install "kff"
  end

  test do
    system bin/"kff", "--help"
  end
end
RUBY
