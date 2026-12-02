class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.1.5"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.5/eqty-faucet-0.1.5-aarch64-apple-darwin.tar.gz"
      sha256 "cee79043bfa354c28f155b4e475144e62c06c1d8a8e416aa0c7537512a159877"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.5/eqty-faucet-0.1.5-x86_64-apple-darwin.tar.gz"
      sha256 "621a76b886435456fbb6bcd10aea15c4940c8bc0b5593da6f450df6952b173f4"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.5/eqty-faucet-0.1.5-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "6d9dd26e158795ad31d218c562f68378fd9b61ad20586eec6436d1fdc1a3cd1b"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.5/eqty-faucet-0.1.5-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "28a6dee0a1bcd389b4b3a1b098941d2acbe9025195bb201e0287af3af56c0622"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.1.5", shell_output("#{bin}/eqty-faucet --version")
  end
end
