{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs?ref=nixos-unstable";
    nixlib.url = "github:nix-util/nixlib";

    kani-flake.url = "github:trantorian1/kani-flake";
    kani-flake.inputs.nixpkgs.follows = "nixpkgs";

    opencode-sandbox.url = "github:OpencodeSandbox/opencode-sandbox?ref=feat/opencodev2";
    opencode-sandbox.inputs.nixpkgs.follows = "nixpkgs";
    opencode-sandbox.inputs.nixlib.follows = "nixlib";
  };

  outputs = {nixlib, ...} @ inputs:
    nixlib.flake inputs ({
      self,
      nixpkgs,
      lib,
      ...
    }: {
      systems = ["x86_64-linux"];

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
              git.remote.url = "https://github.com/Trantorian1/arena";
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

              actionlint
              cargo-bolero
              gcc

              kani-flake'.packages.kani
              (kani-flake'.packages.rust-bin.override {
                extensions = [
                  "rust-analyzer"
                  "rust-src"
                  "rustfmt"
                  "miri"
                ];
              })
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
