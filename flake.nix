{
  description = "imessage-database: reader for the macOS iMessage database";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    {
      self,
      nixpkgs,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      inherit (nixpkgs) lib;

      eachSystem = lib.genAttrs systems;

      pkgsFor = nixpkgs.legacyPackages;

      formatter = eachSystem (system: pkgsFor.${system}.treefmt.withConfig ./nix/treefmt.nix);

      devShells = eachSystem (system: import ./nix/shell.nix { pkgs = pkgsFor.${system}; });
    in
    {
      inherit devShells formatter;

      checks = eachSystem (system: {
        cargo-test = pkgsFor.${system}.callPackage ./nix/cargo-test.nix { };
        devshell-default = devShells.${system}.default;
        formatting = formatter.${system}.check self;
      });
    };
}
