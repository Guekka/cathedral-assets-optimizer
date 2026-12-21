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
    devShells =
      forEachSystem
      (system: let
        pkgs = nixpkgs.legacyPackages.${system};
      in {
        default = pkgs.mkShell {
          nativeBuildInputs = [
            pkgs.cmake
            pkgs.cargo
            pkgs.clippy
            pkgs.ninja
            pkgs.pkg-config
            pkgs.vcpkg
            pkgs.gcc
            pkgs.rustc
            pkgs.rustfmt
            pkgs.gcovr
            pkgs.libgccjit
            pkgs.lz4
            pkgs.zip
            pkgs.zlib
          ];
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          shellHook = ''
            if [ -z "''${VCPKG_ROOT:-}" ]; then
              export VCPKG_ROOT="${pkgs.vcpkg}/share/vcpkg"
            fi
          '';
        };
      });
  };
}
