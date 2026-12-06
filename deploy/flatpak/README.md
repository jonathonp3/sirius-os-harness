# Flatpak repository

The Host serves two GPG-signed Flatpak repositories:

```text
http://192.168.50.249:8768/vega
http://192.168.50.249:8768/lyra
```

Repository state:

```text
/var/home/jonathon/Documents/flatpak-host/vega
/var/home/jonathon/Documents/flatpak-host/lyra
```

The service is:

```text
sirius-flatpak-repo.service
```

Add a remote from a normal user session:

```bash
flatpak remote-add --user \
  --gpg-import=/var/home/jonathon/Documents/flatpak-build/sirius-flatpak.gpg \
  house-vega http://192.168.50.249:8768/vega

flatpak remote-add --user \
  --gpg-import=/var/home/jonathon/Documents/flatpak-build/sirius-flatpak.gpg \
  house-lyra http://192.168.50.249:8768/lyra
```

Install and update:

```bash
flatpak install --user house-vega org.jonathonp3.Vega.Gtk
flatpak install --user house-lyra org.siriusos.Lyra.Electron
flatpak update --user org.jonathonp3.Vega.Gtk
flatpak update --user org.siriusos.Lyra.Electron
```

The GPG public key is `sirius-flatpak.asc`; the `.flatpakrepo` files also embed
it. The repository summary and app commits are both signed. Flatpak rejected
unsigned commits until `flatpak build-sign` was run, which is the validation
that makes this a real trusted repository.
