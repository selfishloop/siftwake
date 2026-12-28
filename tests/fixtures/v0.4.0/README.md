0.4.0 sürümünün kendi koduyla yazılmış küçük bir veritabanı. Sözlüklü bir run
(FDBLOG05), sözlüksüz bir run ve log (FDBLOG04), belge kayıtlarının eski bütün
biçimleri (`OFF1`, `OFZ1`, `OFZ2`), 256 KiB üstü bir belge ve bir silme içerir.
Metinler `src/engine/compressed_tests.rs` içindeki sentetik belgelerdir; gerçek
veri yoktur. Alt dize dizini (`.grams.idx`) büyüklüğü yüzünden çıkarıldı, motor
yeniden kurar. `a_database_of_release_0_4_0_reads_and_becomes_current` testi bir
kopyasını okur, yazar, birleştirir ve kurtarır; bu dosyalar değiştirilmez.
