{
  description = "Zipzi 2D skeletal animation editor (GPUI + wgpu) for Linux/Wayland";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;

      mkRuntimeLibs =
        pkgs: with pkgs; [
          wayland
          libxkbcommon
          vulkan-loader
          libGL
          fontconfig
          freetype
          libxcb
          libx11
          libxcursor
          libxi
          libxrandr
        ];

      mkBuildInputs =
        pkgs: with pkgs; [
          fontconfig
          freetype
          libxkbcommon
          wayland
          vulkan-loader
          openssl
          libxcb
          libx11
          libxcursor
          libxi
          libxrandr
        ];

      mkPackage =
        pkgs:
        let
          runtimeLibs = mkRuntimeLibs pkgs;
        in
        pkgs.rustPlatform.buildRustPackage {
          pname = "zipzi-editor";
          version = "0.8.0-alpha.2";
          src = self;

          cargoLock = {
            lockFile = ./Cargo.lock;
            outputHashes = {
              "gpui-base-0.7.3" = "sha256-fZCxp+4UtQOGRd27q66FYbRMRQ/jDrpebL3ULtJGKjg=";
            };
          };

          cargoBuildFlags = [
            "-p"
            "zipzi-editor"
            "--bin"
            "zipzi-editor"
          ];

          doCheck = false;

          nativeBuildInputs = with pkgs; [
            pkg-config
            cmake
            makeWrapper
            copyDesktopItems
          ];

          buildInputs = mkBuildInputs pkgs;

          desktopItems = [
            (pkgs.makeDesktopItem {
              name = "zipzi-editor";
              desktopName = "Zipzi 2D";
              genericName = "2D Skeletal Animation Editor";
              comment = "2D skeletal and Live2D animation editor built with GPUI";
              exec = "zipzi-editor %F";
              icon = "zipzi-editor";
              terminal = false;
              categories = [
                "Graphics"
                "2DGraphics"
                "AudioVideo"
              ];
              startupWMClass = "zipzi-editor";
              mimeTypes = [ "application/x-zipzi" ];
            })
          ];

          postInstall = ''
            install -Dm644 crates/zipzi-editor/assets/app-icons/zipzi-editor-icon.svg \
              "$out/share/icons/hicolor/scalable/apps/zipzi-editor.svg"
            install -Dm644 crates/zipzi-editor/assets/app-icons/zipzi-editor-icon-vector.png \
              "$out/share/icons/hicolor/512x512/apps/zipzi-editor.png"

            wrapProgram "$out/bin/zipzi-editor" \
              --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath runtimeLibs}"
          '';

          meta = with pkgs.lib; {
            description = "Zipzi 2D skeletal animation editor";
            license = licenses.gpl3Only;
            mainProgram = "zipzi-editor";
            platforms = platforms.linux;
          };
        };
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          zipzi-editor = mkPackage pkgs;
        in
        {
          inherit zipzi-editor;
          default = zipzi-editor;
        }
      );

      apps = forAllSystems (system: {
        zipzi-editor = {
          type = "app";
          program = "${self.packages.${system}.zipzi-editor}/bin/zipzi-editor";
        };
        default = self.apps.${system}.zipzi-editor;
      });

      devShells = forAllSystems (
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          runtimeLibs = mkRuntimeLibs pkgs;
        in
        {
          default = pkgs.mkShell {
            nativeBuildInputs = with pkgs; [
              rustc
              cargo
              clippy
              rustfmt
              rust-analyzer
              pkg-config
              cmake
            ];

            buildInputs = mkBuildInputs pkgs;

            shellHook = ''
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath runtimeLibs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              echo "Zipzi 2D devShell ready (Wayland + Vulkan)."
              echo "Run editor: cargo run --locked -p zipzi-editor"
            '';
          };
        }
      );

      overlays.default = final: _prev: {
        zipzi-editor = self.packages.${final.stdenv.hostPlatform.system}.zipzi-editor;
      };

      homeManagerModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.zipzi-editor;
        in
        {
          options.programs.zipzi-editor = {
            enable = lib.mkEnableOption "Zipzi 2D skeletal animation editor";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.zipzi-editor;
              description = "The zipzi-editor package to install.";
            };
          };

          config = lib.mkIf cfg.enable {
            home.packages = [ cfg.package ];
          };
        };
    };
}
