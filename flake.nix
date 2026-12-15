{
  description = "A personal terminal app with horizontally scrolling columns";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs?ref=nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    nur-packages = {
      url = "github:Omochice/nur-packages";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    git-hooks = {
      url = "github:cachix/git-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    {
      self,
      nixpkgs,
      treefmt-nix,
      flake-utils,
      nur-packages,
      git-hooks,
      crane,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [
            nur-packages.overlays.default
          ];
        };
        craneLib = crane.mkLib pkgs;
        # SpiderMonkey takes far longer to build than everything else, so mozjs_sys links the
        # archive it publishes for each release instead of the one its build script would download.
        mozjsArchive =
          let
            source =
              (pkgs.callPackage ./_sources/generated.nix { })
              ."libmozjs-${pkgs.stdenv.hostPlatform.rust.rustcTarget}";
            lockedVersion =
              (pkgs.lib.findSingle (package: package.name == "mozjs_sys") null null
                (builtins.fromTOML (builtins.readFile ./Cargo.lock)).package
              ).version;
          in
          # Evaluation fails here so that a lockfile update that skipped `nix run .#nvfetcher` cannot build against the archive of another release.
          assert pkgs.lib.assertMsg (source.version == lockedVersion)
            "_sources has the SpiderMonkey archive of mozjs_sys ${source.version}, but Cargo.lock pins ${lockedVersion}; run `nix run .#nvfetcher`";
          source.src;
        # Only the Rust sources, so that editing the flake or docs does not rebuild the app.
        src = pkgs.lib.fileset.toSource {
          root = ./.;
          fileset = pkgs.lib.fileset.unions [
            ./Cargo.lock
            ./Cargo.toml
            ./crates
            ./src
          ];
        };
        plainVendorDir = craneLib.vendorCargoDeps { inherit src; };
        # These run cbindgen from their build scripts.
        cbindgenMozjsCrates = [
          # keep-sorted start
          "mozjs_collator_glue"
          "mozjs_locale_glue"
          "mozjs_normalizer_glue"
          "mozjs_properties_glue"
          "mozjs_unicode_bidi_ffi"
          # keep-sorted end
        ];
        cargoVendorDir = craneLib.vendorCargoDeps {
          inherit src;
          # cbindgen calls `cargo metadata` against the lockfile these crates were published with,
          # which resolves versions this vendor directory does not have.
          # Their lockfile is replaced with this crate's, pruned here because `cargo metadata`
          # rewrites an unpruned one and the vendor directory is read-only during the build.
          overrideVendorCargoPackage =
            package: drv:
            if builtins.elem package.name cbindgenMozjsCrates then
              drv.overrideAttrs (old: {
                nativeBuildInputs = (old.nativeBuildInputs or [ ]) ++ [ pkgs.cargo ];
                postPatch = (old.postPatch or "") + ''
                  install -m 644 ${./Cargo.lock} Cargo.lock
                  export CARGO_HOME=$(mktemp -d)
                  cp ${plainVendorDir}/config.toml $CARGO_HOME/config.toml
                  cargo metadata --offline --format-version 1 > /dev/null
                '';
              })
            else
              drv;
        };
        craneArgs = {
          # cleanCargoSource would drop the shaders and other assets of the vendored crates.
          inherit src cargoVendorDir;
          # The whole workspace, so that the cached dependencies also cover what only the tests of the crates need.
          cargoExtraArgs = "--locked --workspace";
          strictDeps = true;
          nativeBuildInputs = [
            pkgs.rustPlatform.bindgenHook
            # stylo generates its style properties with a Python script.
            pkgs.python3
          ];
          MOZJS_ARCHIVE = mozjsArchive;
        };
        treefmt = treefmt-nix.lib.evalModule pkgs (
          { ... }:
          let
            rumdlConfig = (pkgs.formats.toml { }).generate "rumdl.toml" {
              # keep-sorted start
              MD004.style = "dash";
              MD007.indent = 4;
              MD007.style = "fixed";
              MD041.enabled = false;
              MD049.style = "underscore";
              MD050.style = "asterisk";
              MD055.style = "leading-and-trailing";
              MD060.enabled = true;
              MD060.style = "aligned";
              MD077.enabled = false;
              global.line_length = 0;
              # keep-sorted end
            };
          in
          {
            projectRootFile = "flake.nix";
            settings.global.excludes = [
              "_sources/*"
            ];
            settings.formatter.rumdl-format.options = [
              "--config"
              (toString rumdlConfig)
            ];
            programs = {
              # keep-sorted start block=yes
              formatjson5 = {
                enable = true;
                indent = 2;
              };
              keep-sorted.enable = true;
              nixfmt.enable = true;
              rumdl-format.enable = true;
              toml-sort.enable = true;
              yamlfmt = {
                enable = true;
                settings = {
                  formatter = {
                    type = "basic";
                    retain_line_breaks_single = true;
                  };
                };
              };
              # keep-sorted end
            };
          }
        );
        pre-commit-check = git-hooks.lib.${system}.run {
          src = ./.;
          package = pkgs.prek;
          hooks = {
            clippy = {
              enable = true;
              # Through the rust shell rather than the hook's own cargo, because checking the workspace runs the build scripts of Servo's dependencies, which need the SpiderMonkey archive and bindgen's environment that only the shell sets.
              entry = "nix develop .#rust --command cargo clippy --workspace --all-targets -- -D warnings";
              files = "\\.rs$|Cargo\\.(toml|lock)$";
              stages = [ "pre-push" ];
            };
            # Claude Code sets CLAUDECODE; humans are covered by the pre-push hook
            gitleaks-commit = {
              enable = true;
              name = "gitleaks (claude commit)";
              entry = pkgs.lib.getExe (
                pkgs.writeShellApplication {
                  name = "gitleaks-when-claude";
                  runtimeInputs = [ pkgs.gitleaks ];
                  text = ''
                    if [ -z "''${CLAUDECODE:-}" ]; then
                      exit 0
                    fi
                    gitleaks git --pre-commit --staged --no-banner --redact
                  '';
                }
              );
              pass_filenames = false;
              stages = [ "pre-commit" ];
            };
            gitleaks-push = {
              enable = true;
              name = "gitleaks";
              entry = "${pkgs.lib.getExe pkgs.gitleaks} git --no-banner --redact";
              pass_filenames = false;
              stages = [ "pre-push" ];
            };
            treefmt = {
              enable = true;
              packageOverrides.treefmt = treefmt.config.build.wrapper;
              stages = [ "pre-push" ];
            };
          };
        };
        devPackages = rec {
          # keep-sorted start block=yes
          actions = with pkgs; [
            actionlint
            ghalint
            zizmor
          ];
          renovate = [
            pkgs.cargo
            pkgs.renovate
            pkgs.rustc
          ];
          rust = with pkgs; [
            cargo
            clippy
            rust-analyzer
            rustc
            rustfmt
          ];
          # keep-sorted end
          default = [
            treefmt.config.build.wrapper
          ]
          ++ actions
          ++ rust;
        };
      in
      {
        # keep-sorted start block=yes
        apps.nvfetcher = {
          type = "app";
          meta.description = "Fetch the SpiderMonkey archives of the mozjs_sys that Cargo.lock pins";
          program = pkgs.lib.getExe (
            pkgs.writeShellApplication {
              name = "nvfetcher";
              runtimeInputs = [
                pkgs.nvfetcher
                # nvfetcher.toml reads the version out of Cargo.lock with it.
                pkgs.perl
              ];
              text = ''
                nvfetcher "$@"
              '';
            }
          );
        };
        checks = {
          # keep-sorted start
          actions =
            pkgs.runCommand "check-actions"
              {
                buildInputs = with pkgs; [
                  actionlint
                  ghalint
                  zizmor
                ];
                src = self;
              }
              ''
                cd $src
                actionlint -config-file .github/actionlint.yaml .github/**/*.{yaml,yml}
                ghalint run
                zizmor .github/workflows .github/actions
                touch $out
              '';
          formatting = treefmt.config.build.check self;
          pre-commit = pre-commit-check;
          # keep-sorted end
        };
        devShells =
          pkgs.lib.pipe devPackages [
            (pkgs.lib.attrsets.mapAttrs (
              name: buildInputs:
              pkgs.mkShell {
                buildInputs = buildInputs ++ pre-commit-check.enabledPackages;
                nativeBuildInputs = craneArgs.nativeBuildInputs;
                inherit (craneArgs) MOZJS_ARCHIVE;
                inherit (pre-commit-check) shellHook;
              }
            ))
          ]
          // {
            coverage = pkgs.mkShell {
              buildInputs = with pkgs; [
                cargo
                cargo-llvm-cov
                rustc
              ];
              # cargo-llvm-cov looks for the LLVM tools in the Rust sysroot, which nixpkgs' rustc does not ship, so it is pointed at the LLVM rustc was built with.
              LLVM_COV = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-cov";
              LLVM_PROFDATA = "${pkgs.rustc.llvmPackages.llvm}/bin/llvm-profdata";
            };
          };
        formatter = treefmt.config.build.wrapper;
        packages.default = craneLib.buildPackage (
          craneArgs
          // {
            # Built separately so that editing omotty's own sources does not rebuild most of the dependencies.
            cargoArtifacts = craneLib.buildDepsOnly craneArgs;
            meta.mainProgram = "omotty";
          }
        );
        # keep-sorted end
      }
    );
}
