{
  description = "yaho: unlock Linux with your face";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  outputs = { nixpkgs, ... }: let
    pkgs = nixpkgs.legacyPackages.x86_64-linux;
  in {
    # yang jalan sebagai user: agent dan jendela. Sisanya dipasang root lewat install.sh
    packages.x86_64-linux.desktop = pkgs.rustPlatform.buildRustPackage {
      pname = "yaho-desktop";
      version = (fromTOML (builtins.readFile ./Cargo.toml)).workspace.package.version;
      src = pkgs.lib.fileset.toSource {
        root = ./.;
        fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./crates ];
      };
      cargoLock.lockFile = ./Cargo.lock;
      cargoBuildFlags = [ "-p" "yaho-agent" "-p" "yaho-window" ];
      YAHO_WTYPE = "${pkgs.wtype}/bin/wtype"; # mengetik login
      doCheck = false; # tesnya lewat `cargo test`
      nativeBuildInputs = [ pkgs.pkg-config ];
      buildInputs = [ pkgs.gtk4 pkgs.gtk4-layer-shell ];
    };

    # buat jendela GTK; Rust-nya dari mise
    devShells.x86_64-linux.default = pkgs.mkShell rec {
      packages = [ pkgs.pkg-config ];
      buildInputs = with pkgs; [ gtk4 gtk4-layer-shell glib cairo pango gdk-pixbuf graphene ];
      # path library ditulis di binary-nya, jadi jalan juga di luar `nix develop`
      CARGO_TARGET_DIR = "target/window"; # flag beda, jangan bikin sisanya dibangun ulang
      RUSTFLAGS = "-C link-arg=-Wl,-rpath,${pkgs.lib.makeLibraryPath buildInputs}";
    };
  };
}
