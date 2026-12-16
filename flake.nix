{
  description = "custom-shell: app launcher, clipboard history, network manager, OSD and notifications";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.rust-overlay.url = "github:oxalica/rust-overlay";
  inputs.rust-overlay.inputs.nixpkgs.follows = "nixpkgs";

  outputs = { self, nixpkgs, rust-overlay }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system}.extend rust-overlay.overlays.default;
      toolchain = pkgs.rust-bin.stable.latest.minimal.override { extensions = [ "clippy" "rustfmt" ]; };
      rustPlatform = pkgs.makeRustPlatform { cargo = toolchain; rustc = toolchain; };
      inherit (pkgs) lib;

      # opened at runtime by GPUI, so the linker does not record them
      runtimeLibs = with pkgs; [ libGL libxkbcommon vulkan-loader wayland ];

      custom-shell = rustPlatform.buildRustPackage {
        pname = "custom-shell";
        version = "0.1.0";
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ];
        };
        cargoLock.lockFile = ./Cargo.lock;

        nativeBuildInputs = with pkgs; [ pkg-config makeWrapper ];
        buildInputs = with pkgs; [ fontconfig freetype libxkbcommon sqlite wayland ];

        env.WL_COPY = "${pkgs.wl-clipboard}/bin/wl-copy";

        # rpath instead of LD_LIBRARY_PATH: launched apps must not inherit it
        postFixup = ''
          patchelf --add-rpath ${lib.makeLibraryPath runtimeLibs} $out/bin/custom-shell
          wrapProgram $out/bin/custom-shell \
            --suffix PATH : ${lib.makeBinPath (with pkgs; [ pulseaudio wireplumber ])}
        '';

        meta.mainProgram = "custom-shell";
      };
    in
    {
      packages.${system}.default = custom-shell;

      devShells.${system}.default = pkgs.mkShell {
        inputsFrom = [ custom-shell ];
        packages = with pkgs; [ rust-analyzer pulseaudio wireplumber wl-clipboard ];
        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
      };
    };
}
