# Standart doğrulama paketi

Ciddi motor değişikliklerinden sonra ve her sürümden önce aynı testler, aynı
boyutlar ve aynı sabit verilerle koşulur. Yerel PC'de test koşulmaz: Linux
Google Cloud VM'inde, Windows Azure VM'inde koşar; PC yalnız yönetir.

## Ne zaman hangisi

| Değişiklik | Koşulacak |
| --- | --- |
| Belge, araç, küçük düzeltme | Değişikliğin kendi testleri, `fmt`, `clippy` |
| Arama veya bellek yolu | `safety speed` |
| Commit, diske yazma sırası, birleştirme, kurtarma | `safety speed soak` + `resets` + `windows` |
| Dosya biçimi değişikliği, sürüm öncesi | Yukarıdakinin tamamı; `long` için karar kullanıcının |

## Bölümler

| Bölüm | İçinde |
| --- | --- |
| `safety` | clippy, bütün testler (C ABI dahil), 104 süreç öldürme, 150 dolu disk, 10 bin belgede modelle doğruluk, 100 bin belgede yazma ve arama sürerken `merge_all`. Biri kalırsa koşu durur. |
| `speed` | Commit (1–10.000 belge), ölçek (10 bin–1 milyon), eşzamanlı okuma/yazma, bellek (7 ayırıcı ayarı), 1 milyonluk ekle/sil, 100 bin belgede doğruluk; SQLite ve Tantivy ile |
| `soak` | 30 dakika sabit ve 30 dakika büyüyen yük. Durum dosyası takılmaları da yazar: 300 ms'yi aşan commit ve p99'u 150 ms'yi aşan arama görülen 10 saniyelik dilimler |
| `long` | 2 saat karışık ve 8 saat sabit yük; iki makineye bölmek için `long-2h` ve `long-8h` |
| `resets` | Yazma sürerken VM'i zorla kapatma; PC'den yönetilir |
| `windows` | fmt, clippy, testler, öldürme, doğruluk, DLL ile önceki sürüm kıyası, 30'ar dakika yük, zorla kapatma; VM'i açar ve kapatır |

Her şey motorun varsayılan ayarıyla (hafif günlük) koşar. Eski doğrudan commit
modu koşulmaz (28 Aralık 2026 kullanıcı kararı). 29 Aralık öncesi sonuçlarda
`default` klasörü, `-default` adımları ve commit'teki `new`/`old` satırları o eski
moddur; yeni sonuçlar `light` klasöründe, `light`/`old-light` satırlarındadır.

Süreyi kısaltmak için `speed` ve `soak` makinelere bölünür: `speed-commit`,
`speed-scale`, `speed-memory`, `speed-churn`, `soak-fixed`, `soak-grow`.
Her makinede aynı anda tek ölçüm koşar; her makinenin ayrı `.env` dosyası olur
(`ENV=.../local-3.env bash tools/validation/run.sh ...`).

## Kullanım

Bir kez: `env.example` dosyasını `local.env` adıyla kopyalayıp doldurun
(Azure için `local-azure.env`; `GROUP VM VM_ID WIP W wssh`). İkisi de commit
edilmez. Git Bash'te:

```bash
bash tools/validation/run.sh start HEAD ONCEKI_SURUM safety speed soak   # koşu adını yazar
bash tools/validation/run.sh status KOSU
bash tools/validation/run.sh resets KOSU 10     # koşu bittikten sonra
bash tools/validation/run.sh windows HEAD ONCEKI_SURUM
bash tools/validation/run.sh fetch KOSU         # docs/benchmarks/suite/KOSU
node tools/validation/compare.cjs docs/benchmarks/suite/ONCEKI docs/benchmarks/suite/KOSU
```

- `WORKTREE` commit edilmemiş dosyaları ölçer; kabul için bir commit kullanın.
- Önceki sürüm aynı test aracıyla derlenir. 0.3.4 öncesi (örneğin v0.3.3) derlenmez;
  o zaman önceki sürüm yerine `-` verin.
- `SMOKE=1` bütün adımları çok küçük boyutla dener. Ölçüm veya kabul değildir.
- Makinede başka ölçüm varsa `start` reddeder.

## Kabul

- `FINISHED PASS` ve bütün zorla kapatmalar PASS olmalı. Koşmayan adım
  `NOT RUN` yazılır, PASS sayılmaz.
- `compare.cjs` %10'dan fazla değişen her sayıyı listeler. `?` işaretli satırda
  tekrarlar arasındaki fark değişimin kendisi kadar büyüktür: yeniden ölçün.
  Kalan her kötüleşme ya düzeltilir ya da raporda gerekçesiyle yazılır.
- `soak` PASS yalnız sonuçların doğru olduğunu söyler. `pauses` satırları
  önceki sürümle karşılaştırılır; artan takılma kötüleşmedir.
- Karşılaştırma aynı VM türünde yapılır (`machine-*.txt`).

## Sınırlar

- Zorla kapatma, fiziksel SSD'nin kendi önbelleğini kaybetmesini denemez.
- Dolu disk testi yalnız `SIFTWAKE-FULL-TEST` işaretli ayrı diskte çalışır.
- Windows'ta dolu disk ve ölçek bölümü yoktur. DLL kıyası, VM'de önceden
  bulunan özel derlemi (`C:\work`) ister.
