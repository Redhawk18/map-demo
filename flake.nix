{
  description = "AscendingGraphics 0.48.0 map rendering example";

  # Use the host's own nixpkgs (flake registry) so the glibc in the dev shell
  # matches the system Mesa/Vulkan drivers in /run/opengl-driver. A different
  # nixpkgs revision can make every GPU driver fail to load (no adapters).
  inputs.nixpkgs.url = "nixpkgs";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
          ];

          # wgpu and winit dlopen these at runtime.
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (
            with pkgs;
            [
              vulkan-loader
              libGL
              wayland
              libxkbcommon
              libx11
              libxcursor
              libxi
              libxrandr
            ]
          );
        };
      });
    };
}
