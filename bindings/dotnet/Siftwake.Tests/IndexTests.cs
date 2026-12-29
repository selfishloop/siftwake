using System.Diagnostics;

namespace Siftwake.Tests;

public sealed class IndexTests : IDisposable
{
    private readonly string root = Path.Combine(Path.GetTempPath(), "siftwake-dotnet-" + Guid.NewGuid().ToString("N"));
    private string Folder(string name = "index") => Path.Combine(root, name);
    private static readonly IndexOptions Manual = new() { BackgroundMaintenance = false };

    public void Dispose()
    {
        if (Directory.Exists(root))
            Directory.Delete(root, true);
    }

    private static SiftwakeStatus StatusOf(Action action) => Assert.Throws<SiftwakeException>(action).Status;

    [Fact]
    public void Versions_agree()
    {
        Assert.Equal(typeof(SiftwakeIndex).Assembly.GetName().Version!.ToString(3), SiftwakeIndex.EngineVersion);
    }

    [Fact]
    public void Writes_searches_and_removes()
    {
        using var index = SiftwakeIndex.Open(Folder("türkçe klasör"));
        index.Upsert(7, "Kitaplarımızdan biri kayboldu", "Kayıp", modified: -5, size: ulong.MaxValue);
        Assert.Equal(2, index.Upsert([new(ulong.MaxValue, "yeni kitap 📚", "Duyuru", 9), new(0, "başka bir şey")]));
        Assert.Equal([7, ulong.MaxValue], index.Search("KİTAP").Ids.Order().ToArray());
        Assert.Equal([ulong.MaxValue], index.Search("kitap", new() { Match = Match.Word }).Ids);
        Assert.Equal([7], index.Search("rımız", new() { Match = Match.Substring }).Ids);
        Assert.Equal([7], index.Search("kayıp").Ids);
        Assert.Equal(new DocumentInfo(-5, ulong.MaxValue), index.GetInfo(7));
        Assert.Null(index.GetInfo(8));
        Assert.Equal([0, 7, ulong.MaxValue], index.GetIds());

        index.Upsert(7, "tamamen farklı");
        Assert.Empty(index.Search("kayıp").Ids);
        index.Remove(7);
        index.Remove(7);
        index.Remove([0, 12345]);
        Assert.Equal([ulong.MaxValue], index.GetIds());
        Assert.Equal(1, index.GetStats().Documents);
    }

    [Fact]
    public void Orders_limits_and_totals()
    {
        using var index = SiftwakeIndex.Open(Folder());
        index.Upsert(Enumerable.Range(1, 300).Select(i => new Document((ulong)i, i == 200 ? "elma elma elma" : $"elma ve başka sözcükler {i}", Modified: i * 7 % 307)));
        ulong[] Ids(Order order) => [.. index.Search("elma", new() { Order = order, Limit = 3 }).Ids];
        var byTime = Enumerable.Range(1, 300).OrderBy(i => i * 7 % 307).Select(i => (ulong)i).ToArray();
        for (var round = 0; round < 2; round++)
        {
            Assert.Equal([1, 2, 3], Ids(Order.Id));
            Assert.Equal(byTime[..3], Ids(Order.OldestFirst));
            Assert.Equal(byTime.Reverse().Take(3), Ids(Order.NewestFirst));
            Assert.Equal(200ul, Ids(Order.Relevance)[0]);
            index.Maintain();
        }
        var all = index.Search("elma", new() { Limit = 200 });
        Assert.Equal(200, all.Ids.Count);
        Assert.True(all.TotalIsExact ? all.Total == 300 : all.Total is >= 200 and <= 300);
        Assert.Throws<ArgumentOutOfRangeException>(() => index.Search("elma", new() { Limit = 0 }));
        Assert.Throws<ArgumentOutOfRangeException>(() => index.Search("elma", new() { Limit = 201 }));
    }

    [Fact]
    public void Filters_by_modified_and_size()
    {
        using var index = SiftwakeIndex.Open(Folder());
        var documents = Enumerable.Range(0, 3000).Select(i => new Document((ulong)i, i % 3 == 0 ? "elma armut" : "elma", Modified: i * 7919L % 3001 - 1500, Size: (ulong)(i * 104729L % 100_003))).ToArray();
        index.Upsert(documents);
        SearchOptions[] all =
        [
            new() { MinModified = 1310 },
            new() { MaxModified = -1400 },
            new() { MinModified = -20, MaxModified = 20 },
            new() { MinSize = 97_000 },
            new() { MaxSize = 2_000 },
            new() { MinSize = 50_000, MaxSize = 60_000, MinModified = 1000, MaxModified = 1400 },
            new() { MinSize = 100_003 },
            new() { MaxSize = 0 },
        ];
        for (var round = 0; round < 2; round++)
        {
            foreach (var filter in all)
                foreach (var word in new[] { "elma", "armut" })
                {
                    var want = documents.Where(d => d.Text.Contains(word)
                        && d.Modified >= (filter.MinModified ?? long.MinValue) && d.Modified <= (filter.MaxModified ?? long.MaxValue)
                        && d.Size >= (filter.MinSize ?? 0) && d.Size <= (filter.MaxSize ?? ulong.MaxValue)).ToArray();
                    Assert.InRange(want.Length, 0, 200);
                    var byId = index.Search(word, filter with { Order = Order.Id, Limit = 200 });
                    Assert.Equal(want.Select(d => d.Id), byId.Ids);
                    Assert.Equal(want.Length, byId.Total);
                    var newest = index.Search(word, filter with { Order = Order.NewestFirst, Limit = 5 });
                    Assert.Equal(want.OrderByDescending(d => d.Modified).Take(5).Select(d => d.Id), newest.Ids);
                    Assert.Equal(want.Select(d => d.Id), index.Search(word, filter with { Limit = 200 }).Ids.Order());
                }
            index.Maintain();
        }
        Assert.Throws<ArgumentOutOfRangeException>(() => index.Search("elma", new() { MinModified = 1, MaxModified = 0 }));
        Assert.Throws<ArgumentOutOfRangeException>(() => index.Search("elma", new() { MinSize = 1, MaxSize = 0 }));
        Assert.Throws<ArgumentOutOfRangeException>(() => index.Search("elma", new() { MinSize = ulong.MaxValue }));
    }

    [Fact]
    public void Survives_reopening_with_and_without_maintenance()
    {
        foreach (var options in new[] { new(), Manual, Manual with { DirectCommits = true, LargeMerges = false } })
        {
            var folder = Folder(Guid.NewGuid().ToString("N"));
            using (var index = SiftwakeIndex.Open(folder, options))
                for (var i = 0ul; i < 20; i++)
                    index.Upsert(i, $"kalıcı belge{i}");
            using (var index = SiftwakeIndex.Open(folder, options))
            {
                Assert.Equal(20, index.Search("kalıcı").Total);
                Assert.Equal([13ul], index.Search("belge13").Ids);
            }
        }
    }

    [Fact]
    public void A_refused_batch_writes_nothing()
    {
        using var index = SiftwakeIndex.Open(Folder());
        Assert.Equal(SiftwakeStatus.InvalidArgument, StatusOf(() => index.Upsert([new(1, "a"), new(1, "b")])));
        Assert.ThrowsAny<ArgumentException>(() => index.Upsert([new(1, "a"), new(2, "yarım \ud83d")]));
        Assert.ThrowsAny<ArgumentException>(() => index.Upsert([new(1, "a"), new(2, null!)]));
        Assert.Equal(SiftwakeStatus.LimitExceeded, StatusOf(() => index.Upsert([new(1, "a"), new(2, new string('x', 32 << 20))])));
        Assert.Equal(0, index.Upsert([]));
        Assert.Empty(index.GetIds());
        index.Upsert(1, "sonra yazılan");
        Assert.Equal([1ul], index.Search("sonra").Ids);
    }

    [Fact]
    public void Errors_have_their_status_and_message()
    {
        using var index = SiftwakeIndex.Open(Folder());
        var error = Assert.Throws<SiftwakeException>(() => index.Search("ab", new() { Match = Match.Substring }));
        Assert.Equal(SiftwakeStatus.TermTooShort, error.Status);
        Assert.True(error.Message.Length > "TermTooShort: ".Length, error.Message);
        Assert.Equal(SiftwakeStatus.Locked, StatusOf(() => SiftwakeIndex.Open(Folder())));
        Assert.ThrowsAny<ArgumentException>(() => SiftwakeIndex.Open(" "));
    }

    [Fact]
    public void Reads_documents_back_as_written()
    {
        Document[] documents =
        [
            new(0, ""),
            new(1, "İSTANBUL Iğdır\r\n\0 📚", "Başlık", -7, ulong.MaxValue),
            new(2, new string('ş', 8 * 1024 - 1), "x"),
            new(3, new string('ş', 8 * 1024), "x"),
            new(ulong.MaxValue, string.Concat(Enumerable.Range(0, 300_000).Select(i => $"kelime{i} ")), "Uzun", long.MaxValue, 5),
        ];
        using (var index = SiftwakeIndex.Open(Folder()))
        {
            index.Upsert(documents);
            for (var round = 0; round < 2; round++)
            {
                foreach (var document in documents)
                    Assert.True(document == index.Get(document.Id), $"document {document.Id}, round {round}");
                index.Flush();
                index.Maintain();
            }
            Assert.Null(index.Get(99));
            index.Remove(1);
            Assert.Null(index.Get(1));
        }
        using var again = SiftwakeIndex.Open(Folder(), new() { StoreTitles = false });
        Assert.Equal(documents[4], again.Get(ulong.MaxValue));
        again.Upsert(5, "gövde", "başlık");
        Assert.Equal(new Document(5, "gövde"), again.Get(5));
        again.Dispose();
        Assert.Throws<ObjectDisposedException>(() => again.Get(5));
    }

    [Fact]
    public async Task Reads_a_whole_document_while_it_is_replaced()
    {
        using var index = SiftwakeIndex.Open(Folder());
        // Lengths on both sides of the first buffer; each version is one letter.
        Document Version(int n) => new(1, new string((char)('a' + n % 26), n % 2 == 0 ? 10 : 40_000 + n * 100), $"{n % 26}", n);
        index.Upsert([Version(0)]);
        var reads = 0;
        var done = false;
        var reader = Task.Run(() =>
        {
            while (!Volatile.Read(ref done))
            {
                var got = index.Get(1)!.Value;
                Assert.True(got == Version((int)got.Modified), $"mixed version {got.Modified}");
                reads++;
            }
        });
        for (var n = 1; n <= 300; n++)
            index.Upsert([Version(n)]);
        Volatile.Write(ref done, true);
        await reader;
        Assert.True(reads > 0);
        Assert.Equal(Version(300), index.Get(1));
    }

    [Fact]
    public void Titles_can_be_left_out()
    {
        using var index = SiftwakeIndex.Open(Folder(), new() { StoreTitles = false });
        index.Upsert(1, "gövde", "başlık");
        Assert.Empty(index.Search("başlık").Ids);
        Assert.Equal([1ul], index.Search("gövde").Ids);
    }

    [Fact]
    public void Background_maintenance_reaches_the_end_and_merges_on_request()
    {
        using var index = SiftwakeIndex.Open(Folder());
        for (var i = 0; i < 30; i++)
            index.Upsert(Enumerable.Range(i * 200, 200).Select(n => new Document((ulong)n, $"ortak kelime{n} " + new string('x', 300))));
        index.MergeAll();
        var clock = Stopwatch.StartNew();
        while (index.GetStats() is var s && (s.Files != 1 || index.Tick(TimeSpan.Zero) != MaintenanceState.Idle))
        {
            Assert.Null(index.MaintenanceError);
            Assert.True(clock.Elapsed < TimeSpan.FromSeconds(60), $"still {s}");
            Thread.Sleep(10);
        }
        Assert.Equal([4321ul], index.Search("kelime4321").Ids);
        var stats = index.GetStats(withBytes: true);
        Assert.True(stats.DiskBytes > 0 && stats.DocumentBytes > 6000, stats.ToString());
    }

    [Fact]
    public async Task Threads_share_an_index_and_closing_ends_them()
    {
        var index = SiftwakeIndex.Open(Folder());
        index.Upsert(Enumerable.Range(0, 2000).Select(n => new Document((ulong)n, $"sabit s{n % 10}")));
        var searches = 0;
        var threads = Enumerable.Range(0, 6).Select(t => Task.Factory.StartNew(() =>
        {
            try
            {
                for (var n = 0; ; n++)
                {
                    if (t == 0)
                        index.Upsert((ulong)(5000 + n), "sonradan eklenen");
                    else
                    {
                        Assert.Equal(200, index.Search($"sabit s{n % 10}", new() { Limit = 200, Match = Match.Word }).Ids.Count);
                        Interlocked.Increment(ref searches);
                    }
                }
            }
            catch (ObjectDisposedException) { }
        }, TaskCreationOptions.LongRunning)).ToArray();
        Thread.Sleep(1000);
        index.Dispose();
        index.Dispose();
        await Task.WhenAll(threads).WaitAsync(TimeSpan.FromSeconds(20));
        Assert.True(searches > 0);
        Assert.Throws<ObjectDisposedException>(() => index.Search("sabit"));
        Assert.Throws<ObjectDisposedException>(() => index.Upsert([]));
        using var again = SiftwakeIndex.Open(Folder());
        Assert.Equal(200, again.Search("s3", new() { Match = Match.Word, Limit = 200 }).Ids.Count);
    }

    [Fact]
    public void Backs_up_while_open()
    {
        using var index = SiftwakeIndex.Open(Folder());
        index.Upsert(1, "yedeklenen");
        Assert.Equal(1, index.Backup(Folder("copy")).Documents);
        index.Upsert(2, "yedekten sonra");
        using var copy = SiftwakeIndex.Open(Folder("copy"));
        Assert.Equal([1ul], copy.GetIds());
        Assert.ThrowsAny<SiftwakeException>(() => index.Backup(Folder("copy")));
    }

    [Fact]
    public void Checks_warns_and_recovers()
    {
        Assert.Equal(SiftwakeStatus.NotFound, StatusOf(() => SiftwakeIndex.Recover(Folder("none"), Folder("new"))));
        using (var index = SiftwakeIndex.Open(Folder(), Manual))
        {
            index.Upsert(Enumerable.Range(0, 500).Select(n => new Document((ulong)n, $"no{n} " + string.Concat(Enumerable.Range(0, 40).Select(k => (char)('a' + (n * 31 + k * k) % 26))))));
            index.Flush();
            index.Maintain();
            Assert.Null(index.GetCheck());
            index.StartCheck();
            index.Maintain();
            var check = index.GetCheck()!;
            Assert.True(check is { Finished: true, Running: false, DamagedDocuments: 0, DamagedSources: 0 }, check.ToString());
            index.StartCheck();
            index.CancelCheck();
            Assert.Null(index.GetCheck());
        }
        var source = new DirectoryInfo(Folder()).GetFiles("*.fdb").MaxBy(f => f.Length)!;
        using (var file = source.Open(FileMode.Open, FileAccess.ReadWrite))
        {
            file.Position = file.Length / 2;
            var old = file.ReadByte();
            file.Position--;
            file.WriteByte((byte)(old ^ 0x55));
        }
        var warnings = new List<IndexWarning>();
        using (var index = SiftwakeIndex.Open(Folder()))
        {
            index.Warning += w => { lock (warnings) warnings.Add(w); };
            index.StartCheck();
            var clock = Stopwatch.StartNew();
            while (true)
            {
                lock (warnings)
                    if (warnings.Any(w => w.Kind == WarningKind.CheckFoundDamage && w.Message.Length > 0))
                        break;
                Assert.True(clock.Elapsed < TimeSpan.FromSeconds(30), "no warning");
                Thread.Sleep(10);
            }
            var check = index.GetCheck()!;
            Assert.Equal(1, check.DamagedSources);
            Assert.Equal(check.DamagedDocuments, check.DamagedIds.Count);
        }
        var report = SiftwakeIndex.Recover(Folder(), Folder("new"));
        Assert.Equal(500, report.Documents + report.LostDocuments);
        Assert.InRange(report.LostDocuments, 0, 5);
        using var recovered = SiftwakeIndex.Open(Folder("new"));
        Assert.Equal(report.Documents, recovered.GetStats().Documents);
        Assert.DoesNotContain(recovered.GetIds(), id => report.LostIds.Contains(id));
    }
}
