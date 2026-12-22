# Birleştirme kuralı modeli (22 Aralık 2026, 0.3.6 hazırlığı)

`node sim.cjs` seçme kuralını (`select_merge`, küçük ve büyük şerit) süreleri
benzeterek çalıştırır; belge yazmaz. Ölçüm değildir, aday eler.

- Tutan: 1 milyon yüklemede model 15–17 parça bırakıyor, VM'de 16–18.
- Tutmayan: commit beklemeleri modelde ölçülenden uzun; bu sütunla karar verme.
- Aday: en az 8, en çok 16 parça birleştir; yeniden birleşemeyecek ama %75'ten
  az dolu çıktı üretme. Modelde 1 milyonda parça ~16 → 14, birleştirmenin
  yazdığı 3,1 → 2,0 kat. Küçük commit'te kazanç az (7,7 → 6,6).
- Bedel adayı: tek birleştirmede 16 girdi, daha çok açık dosya ve RAM; arada
  daha çok parça. Ölçülmedi.
- Açık soru: 1 milyonda yazılan 12,2 GB'ın birleştirmeyle açıklanamayan kısmı
  büyük görünüyor. Önce dosya türüne göre döküm ölçülmeli.
