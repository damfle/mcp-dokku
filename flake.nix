{
  description = "mcp-dokku - MCP server that inspects and manages a Dokku host over SSH";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/1d060086d60cb76a40cf37109f979d88a5bd6396";
  };

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "riscv64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs { inherit system; }));
    in
    {
      packages = forAllSystems (pkgs:
        let
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          # Cargo.lock is gitignored (project policy: no committed lockfiles),
          # so generate it from the manifests at build time. The source copy
          # in the flake excludes gitignored files, so we regenerate the lock
          # inside a wrapper derivation before handing the tree to
          # buildRustPackage.
          srcWithLock = pkgs.stdenv.mkDerivation {
            name = "mcp-dokku-src-with-lock";
            dontUnpack = true;
            nativeBuildInputs = [ pkgs.cargo ];
            buildPhase = ''
              cp -r ${self.outPath} src
              chmod -R u+w src
              cd src
              cargo generate-lockfile
              cd ..
              mv src $out
            '';
            dontInstall = true;
            dontFixup = true;
          };
          mcp-dokku = pkgs.rustPlatform.buildRustPackage {
            pname = "mcp-dokku";
            inherit version;
            src = srcWithLock;
            # No committed Cargo.lock (gitignored per project policy).
            # cargoHash pins the full dependency tree: it is the recursive
            # sha256 of the fetchCargoVendor staging output for the lockfile
            # generated from the manifests (`cargo generate-lockfile` above).
            # Regenerate with `nix build .#default` after dependency changes
            # and paste the "got:" hash from the mismatch error.
            cargoHash = "sha256-T9iUjr1MjCMlvmnNpFaxdgpDMbptaDzmjo3VIPiL5VI=";
            cargoBuildFlags = [ "--package" "mcp-dokku" ];
            doCheck = false;
            meta = with pkgs.lib; {
              description = "MCP server that inspects and manages a Dokku PaaS host over SSH";
              homepage = "https://github.com/damfle/mcp-dokku";
              license = licenses.mit;
              mainProgram = "mcp-dokku";
            };
          };
        in
        {
          inherit mcp-dokku;
          default = mcp-dokku;
        }
      );

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = "${self.packages.${pkgs.stdenv.hostPlatform.system}.default}/bin/mcp-dokku";
          meta = with pkgs.lib; {
            description = "MCP server that inspects and manages a Dokku PaaS host over SSH";
            homepage = "https://github.com/damfle/mcp-dokku";
            license = licenses.mit;
          };
        };
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc
            cargo
            rustfmt
            clippy
            rust-analyzer
            cargo-nextest
            cargo-audit
          ];
          RUST_BACKTRACE = 1;
        };
      });
    };
}
