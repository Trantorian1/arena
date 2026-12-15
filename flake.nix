{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs?ref=nixos-unstable";
    nixlib.url = "github:nix-util/nixlib";

    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";

    kani-flake.url = "github:trantorian1/kani-flake";
    kani-flake.inputs.nixpkgs.follows = "nixpkgs";
    kani-flake.inputs.rust-overlay.follows = "rust-overlay";

    opencode-sandbox.url = "github:OpencodeSandbox/opencode-sandbox?ref=feat/opencodev2";
    opencode-sandbox.inputs.nixpkgs.follows = "nixpkgs";
    opencode-sandbox.inputs.nixlib.follows = "nixlib";
  };

  outputs = {nixlib, ...} @ inputs:
    nixlib.flake inputs ({
      self,
      nixpkgs,
      rust-overlay,
      lib,
      ...
    }: {
      systems = ["x86_64-linux"];

      overlays = {inherit (rust-overlay.overlays) rust-overlay;};

      pkgsOverlays = lib.attrValues self.overlays;

      perSystem = {
        self',
        opencode-sandbox',
        kani-flake',
        pkgs,
        lib,
        libpkgs,
        ...
      }: {
        formatter = pkgs.alejandra;

        packages = {
          sandbox = opencode-sandbox'.packages.sandbox.override {
            opencode-sandbox = {
              git.remote.url = "https://github.com/Trantorian1/arena_static";
              git.shutdown.pushOnExit = false;
              git.withLocalChanges = true;

              limits.mem = 32768;
              limits.vcpu = 8;

              forwardPorts = [8888];
              env.extend = [self'.packages.devenv];
              opencode.config.mountHomeConfig = true;
            };
          };

          devenv = libpkgs.mkEnv {
            packages = with pkgs; [
              self'.formatter

              cargo-bolero
              gcc

              actionlint
              rumdl
              yamlfmt

              kani-flake'.packages.kani
              (rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
            ];
          };
        };

        devShells = {
          default = pkgs.mkShell {
            packages = [self'.packages.devenv];
          };
        };
      };
    });
}
