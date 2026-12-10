# Maintainer: daniel-baf
pkgname=hyprtablet
pkgver=0.2.0
pkgrel=1
pkgdesc='Native GTK utility for mapping graphics tablets to monitors on Hyprland'
arch=('x86_64' 'aarch64')
url='https://github.com/daniel-baf/hyprtablet'
license=('MIT')
depends=('gtk4' 'libadwaita' 'hyprland')
optdepends=('opentabletdriver: ExpressKey shortcuts')
makedepends=('cargo')
source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
sha256sums=('SKIP')

build() {
  cd "$pkgname-$pkgver"
  cargo build --release --locked
}

check() {
  cd "$pkgname-$pkgver"
  cargo test --release --locked
}

package() {
  cd "$pkgname-$pkgver"
  install -Dm755 target/release/hyprtablet "$pkgdir/usr/bin/hyprtablet"
  install -Dm644 dev.hyprtablet.Hyprtablet.desktop "$pkgdir/usr/share/applications/dev.hyprtablet.Hyprtablet.desktop"
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
