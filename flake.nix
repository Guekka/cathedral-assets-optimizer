{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    systems.url = "github:nix-systems/default";
  };

  outputs = {
    nixpkgs,
    systems,
    ...
  }: let
    forEachSystem = nixpkgs.lib.genAttrs (import systems);
  in {
    devShells = forEachSystem (system: let
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      default = pkgs.mkShell {
        nativeBuildInputs = with pkgs; [
          cargo
          cargo-about
          clippy
          cmake
          gcc
          ninja
          pkg-config
          rustc
          rustfmt
        ];
        buildInputs = with pkgs; [
          zlib
          fontconfig
          libGL
          libxkbcommon
          wayland
          libx11
          libxcursor
          libxi
          libxrandr
          libxcb
        ];
        RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        shellHook = ''
          export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath [pkgs.libxkbcommon]}:''${LD_LIBRARY_PATH:-}"
        '';
      };
    });
  };
}
