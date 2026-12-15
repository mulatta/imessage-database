{
  lib,
  rustPlatform,
}:
rustPlatform.buildRustPackage {
  pname = "imessage-database";
  inherit ((lib.importTOML ../Cargo.toml).package) version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../src
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  # cargoSetupHook would export LIBSQLITE3_SYS_USE_PKG_CONFIG=1 and link nixpkgs sqlite instead of the bundled one.
  dontCargoUseSystemLibs = true;
}
