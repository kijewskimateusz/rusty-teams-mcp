{
  description = "On-demand Teams MCP server for macOS on Apple Silicon";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      pkgs = nixpkgs.legacyPackages.aarch64-darwin;
      inherit (pkgs) lib;
      workspace = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace;
      server = pkgs.rustPlatform.buildRustPackage {
        pname = "teams-mcp";
        version = workspace.package.version;
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions (
            [ ./Cargo.lock ./Cargo.toml ./LICENSE ]
            ++ map (member: ./. + "/${member}") workspace.members
          );
        };
        cargoLock.lockFile = ./Cargo.lock;
        cargoBuildFlags = [ "-p" "teams-mcp" ];
        cargoTestFlags = [ "-p" "teams-mcp" ];
        nativeBuildInputs = [ pkgs.cmake ];
        buildInputs = [ pkgs.libiconv ];
        meta = {
          mainProgram = "teams-mcp";
          license = lib.licenses.mit;
          platforms = [ "aarch64-darwin" ];
        };
      };
    in
    {
      packages.aarch64-darwin = {
        teams-mcp = server;
        default = server;
      };
    };
}
