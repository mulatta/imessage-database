{ pkgs }:
{
  default = pkgs.mkShell {
    packages = with pkgs; [
      cargo
      clippy
      rust-analyzer
      rustc
      rustfmt
    ];
    RUST_SRC_PATH = pkgs.rustPlatform.rustLibSrc;
  };
}
