class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.1.0"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.0/eqty-faucet-0.1.0-aarch64-apple-darwin.tar.gz"
      sha256 "028ee1cdf51a19194787663029b434329d1d9a783738ae2afa66a8dcc8b2a149"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.0/eqty-faucet-0.1.0-x86_64-apple-darwin.tar.gz"
      sha256 "e44205af4fe20d74f3e7a1d80702e96d65098eb0c6bb7e21739879353b7abe08"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.0/eqty-faucet-0.1.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "5a13bfcd89b4b8c18407988ae7525c70ff4b8b53c655edaf04d3efeb5835b9c4"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.0/eqty-faucet-0.1.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "6c4e03e589d4eea0850ce9ff7d92eb9438dcfe735abb6c64b038830262afef10"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.1.0", shell_output("#{bin}/eqty-faucet --version")
  end
end
