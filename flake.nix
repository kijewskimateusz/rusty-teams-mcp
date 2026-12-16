{
  description = "On-demand Teams MCP server over stdio";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      workspace = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace;
    in
    {
      packages = nixpkgs.lib.genAttrs systems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          inherit (pkgs) lib;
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
            buildInputs = lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.libiconv ];
            meta = {
              mainProgram = "teams-mcp";
              license = lib.licenses.mit;
            };
          };
        in
        {
          teams-mcp = server;
          default = server;
        }
      );
    };
}
