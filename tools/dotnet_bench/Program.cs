// The C# library over a database that tools/native_capi has seeded, with the
// same queries in the same order, to compare with its `matrix` mode.
//
//   search SLOT MATRIX.jsonl BLOCK   queries and totals come from MATRIX.jsonl
//   write SLOT                       reads all documents, empties SLOT, writes them again
using System.Diagnostics;
using System.Globalization;
using System.Text.Json;
using Siftwake;

CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
var slot = args[1];
static void Emit(object value) => Console.WriteLine(JsonSerializer.Serialize(value));
static double Ms(long since) => Stopwatch.GetElapsedTime(since).TotalMilliseconds;
static object Memory()
{
    using var process = Process.GetCurrentProcess();
    return new { private_bytes = process.PrivateMemorySize64, managed_bytes = GC.GetTotalMemory(false), peak_private = process.PeakPagedMemorySize64 };
}

if (args[0] == "search")
{
    var block = int.Parse(args[3]);
    const int samples = 12;
    // (matching, order) -> query -> text and total; -1: too short.
    var expected = new Dictionary<(string, string), SortedDictionary<int, (string Text, uint Total, int Kind)>>();
    foreach (var line in File.ReadLines(args[2]))
    {
        var row = JsonDocument.Parse(line).RootElement;
        if (row.GetProperty("mode").GetString() != "matrix")
            continue;
        var key = (row.GetProperty("matching").GetString()!, row.GetProperty("order").GetString()!);
        if (!expected.TryGetValue(key, out var queries))
            expected[key] = queries = [];
        foreach (var call in row.GetProperty("calls").EnumerateArray())
            queries[call.GetProperty("query").GetInt32()] = (call.GetProperty("text").GetString()!, call.GetProperty("total").GetUInt32(), call.GetProperty("kind").GetInt32());
    }
    var opened = Stopwatch.GetTimestamp();
    using var index = SiftwakeIndex.Open(slot, new() { BackgroundMaintenance = false });
    var openMs = Ms(opened);
    var count = 1 + expected.Values.Max(q => q.Keys.Max());
    foreach (var ((matching, order), queries) in expected)
    {
        var options = new SearchOptions
        {
            Match = matching switch { "prefix" => Match.Prefix, "word" => Match.Word, _ => Match.Substring },
            Order = order switch { "relevance" => Order.Relevance, "mtime_desc" => Order.NewestFirst, _ => Order.Id },
        };
        // Also gives the runtime time to compile the calls.
        for (var i = 0; i < 20; i++)
            foreach (var q in queries.Values)
                index.Search(q.Text, options);
        Thread.Sleep(300);
        for (var sample = 0; sample < samples; sample++)
        {
            var calls = new List<object>();
            for (var n = 0; n < count; n++)
            {
                var q = (n * 17 + sample * 13 + block * 19) % count;
                if (!queries.TryGetValue(q, out var query))
                    continue;
                var at = Stopwatch.GetTimestamp();
                var result = index.Search(query.Text, options);
                var ms = Ms(at);
                if (result.Total != query.Total || result.TotalIsExact != (query.Kind == 0))
                    throw new InvalidOperationException($"{matching} {order} {query.Text}: {result.Total}, expected {query.Total}");
                calls.Add(new { query = q, ms });
            }
            Emit(new { mode = "matrix", matching, order, block, sample, calls });
        }
    }
    var random = new Random(20261229);
    var ids = index.GetIds();
    var gets = new List<double>();
    long characters = 0;
    for (var i = 0; i < 6_000; i++)
    {
        var id = ids[random.Next(ids.Length)];
        var at = Stopwatch.GetTimestamp();
        var document = index.Get(id)!.Value;
        if (i >= 1_000)
            gets.Add(Ms(at));
        characters += document.Text.Length;
    }
    gets.Sort();
    Emit(new { mode = "get", n = gets.Count, p50 = gets[gets.Count / 2], p95 = gets[gets.Count * 95 / 100], mean_characters = characters / 6_000, open_ms = openMs, memory = Memory() });
}
else
{
    List<Document> documents;
    using (var index = SiftwakeIndex.Open(slot, new() { BackgroundMaintenance = false }))
        documents = index.GetIds().Select(id => index.Get(id)!.Value).ToList();
    foreach (var file in Directory.GetFiles(slot))
        File.Delete(file);
    var commits = new List<double>();
    using (var index = SiftwakeIndex.Open(slot, new() { BackgroundMaintenance = false }))
    {
        var start = Stopwatch.GetTimestamp();
        foreach (var batch in documents.Chunk(500))
        {
            var at = Stopwatch.GetTimestamp();
            index.Upsert(batch);
            commits.Add(Ms(at));
        }
        index.Flush();
        var write = Ms(start);
        start = Stopwatch.GetTimestamp();
        index.Maintain();
        var maintain = Ms(start);
        // One call for one document, as a program that follows a folder does.
        var single = new List<double>();
        foreach (var document in documents.Take(200))
        {
            var at = Stopwatch.GetTimestamp();
            index.Upsert(document.Id, document.Text, document.Title, document.Modified, document.Size);
            single.Add(Ms(at));
        }
        index.Maintain();
        if (index.GetStats().Documents != documents.Count)
            throw new InvalidOperationException("documents are missing");
        commits.Sort();
        single.Sort();
        Emit(new { mode = "write", documents = documents.Count, write_ms = write, commit_p50 = commits[commits.Count / 2], commit_p95 = commits[commits.Count * 95 / 100], maintain_ms = maintain, single_p50 = single[100], single_p95 = single[190] });
    }
}
