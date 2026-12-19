Name:           waytray
Version:        1.0.6
Release:        2%{?dist}
Summary:        Accessible system tray and status modules for Wayland (daemon + GTK4 client)

License:        MIT
URL:            https://github.com/Boo15mario/waytray
Source0:        %{name}-%{version}.tar.gz
# cargo vendor output (crates.io dependency closure). The COPR
# builders have no network access, so the build runs fully offline
# against this vendor tree; see the .cargo config written in %%prep.
# The upstream tree ships no Cargo.lock; the lockfile in Source0 was
# generated once with cargo generate-lockfile at packaging time and
# is part of the packaging, not of the component source.
Source1:        %{name}-%{version}-vendor.tar.xz

ExclusiveArch:  %{rust_arches}

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  pkg-config
BuildRequires:  pkgconfig(gtk4)
BuildRequires:  pkgconfig(gtk4-layer-shell-0)
BuildRequires:  pkgconfig(gstreamer-1.0)

Requires:       pulseaudio-utils

%description
WayTray is a compositor-agnostic system tray and status bar for
Wayland with a daemon + client architecture, designed for
accessibility. The daemon (waytray-daemon) caches StatusNotifierItem
tray items over D-Bus and hosts the status modules — battery, audio
volume (via pactl), network, weather, clock, GPU, power profiles,
privacy and user scripts — while the GTK4 client (waytray) presents
them in a fully keyboard-navigable, Orca-readable window.

On the Access OS WM edition the daemon is started from MiracleWM's
startup_apps and the client window is opened on demand. This package
packages Boo15mario's fork of waytray (three commits ahead of
upstream: packaging fixes in the fork's PKGBUILD lineage).

This package is built for Access OS, a Fedora Remix. It is not
provided or supported by the Fedora Project.

%prep
%autosetup -n %{name}-%{version}
# Vendored crates for the offline COPR build.
mkdir -p .cargo
tar -xJf %{SOURCE1} -C .cargo --strip-components=1 || tar -xJf %{SOURCE1}
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"
[source.vendored-sources]
directory = ".cargo/vendor"
EOF

%build
export CARGO_HOME=$PWD/.cargo-home
cargo build --release --locked --offline

%install
install -d %{buildroot}%{_bindir}
install -p -m 0755 target/release/waytray-daemon %{buildroot}%{_bindir}/waytray-daemon
install -p -m 0755 target/release/waytray %{buildroot}%{_bindir}/waytray

%files
%license LICENSE
%doc README.md
%{_bindir}/waytray-daemon
%{_bindir}/waytray

%changelog
* Fri Dec 18 2026 Alek Don Balaberda <alek@boo15mario.com> - 1.0.6-2
- Fix Hermes review findings: validate untrusted SNI pixmap
  dimensions/buffer length in the daemon (max 1024x1024, exact
  width*height*4) and use checked arithmetic in the client; unregister
  watcher items/hosts when their D-Bus owner vanishes so the same
  service can re-register; drain watch-mode script stderr into bounded
  logging so scripts cannot block on a full pipe; preserve the full
  menu model in nested submenus instead of dropping descendants.

* Fri Dec 18 2026 Alek Don Balaberda <alek@boo15mario.com> - 1.0.6-1
- Initial package of waytray 1.0.6 (Boo15mario fork) for the Access
  OS COPR: waytray-daemon and the GTK4 waytray client. Crates.io
  dependencies are vendored (Source1) because the COPR builders
  have no network access; the Cargo.lock was generated at
  packaging time (upstream ships none).
