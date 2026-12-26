{
  description = "min-shell: app launcher, clipboard history, network manager, OSD, notifications and screenshots";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.rust-overlay.url = "github:oxalica/rust-overlay";
  inputs.rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
  inputs.crane.url = "github:ipetkov/crane";

  outputs = { self, nixpkgs, rust-overlay, crane }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system}.extend rust-overlay.overlays.default;
      toolchain = pkgs.rust-bin.stable.latest.minimal.override { extensions = [ "clippy" "rustfmt" ]; };
      craneLib = (crane.mkLib pkgs).overrideToolchain toolchain;
      inherit (pkgs) lib;

      # opened at runtime by GPUI, so the linker does not record them
      runtimeLibs = with pkgs; [ libGL libxkbcommon vulkan-loader wayland ];

      common = {
        pname = "min-shell";
        version = "0.1.0";
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ];
        };
        doCheck = false; # run tests with `cargo test`

        nativeBuildInputs = with pkgs; [ pkg-config makeWrapper ];
        buildInputs = with pkgs; [ fontconfig freetype libxkbcommon sqlite wayland ];

        env.WL_COPY = "${pkgs.wl-clipboard}/bin/wl-copy";
        env.GRIM = "${pkgs.grim}/bin/grim";
      };

      min-shell = craneLib.buildPackage (common // {
        # dependencies are a separate derivation, reused while only src/ changes
        cargoArtifacts = craneLib.buildDepsOnly common;

        # rpath instead of LD_LIBRARY_PATH: launched apps must not inherit it
        postFixup = ''
          patchelf --add-rpath ${lib.makeLibraryPath runtimeLibs} $out/bin/min-shell
          wrapProgram $out/bin/min-shell \
            --suffix PATH : ${lib.makeBinPath (with pkgs; [ pipewire pulseaudio wireplumber ])}
        '';

        meta.mainProgram = "min-shell";
      });
    in
    {
      packages.${system}.default = min-shell;

      devShells.${system}.default = pkgs.mkShell {
        inputsFrom = [ min-shell ];
        packages = with pkgs; [ rust-analyzer grim pipewire pulseaudio wireplumber wl-clipboard ];
        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
      };
    };
}
