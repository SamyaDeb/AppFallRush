// A tiny NUnit-compatible reflection runner for the Arena core tests outside Unity (run-tests.sh).
// Runs every [Test] / [TestCase] method of every public class, with [OneTimeSetUp] / [SetUp] / [TearDown].
// Usage: dotnet t.dll [name-filter]
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Reflection;
using NUnit.Framework;

public static class ArenaTestRunner
{
    public static int Main(string[] args)
    {
        var filter = args.Length > 0 ? args[0] : null;
        int pass = 0, fail = 0, skip = 0;
        var failures = new List<string>();
        var asm = typeof(ArenaTestRunner).Assembly;
        foreach (var type in asm.GetTypes().Where(t => t.IsClass && t.IsPublic && !t.IsAbstract).OrderBy(t => t.FullName))
        {
            var methods = type.GetMethods(BindingFlags.Public | BindingFlags.Instance).Where(m => m.GetCustomAttributes<TestAttribute>().Any() || m.GetCustomAttributes<TestCaseAttribute>().Any()).ToList();
            if (methods.Count == 0)
                continue;
            object fixture;
            try
            {
                fixture = Activator.CreateInstance(type);
                foreach (var m in type.GetMethods().Where(m => m.GetCustomAttributes<OneTimeSetUpAttribute>().Any()))
                    m.Invoke(fixture, null);
            }
            catch (Exception e)
            {
                fail += methods.Count;
                failures.Add(type.Name + " (fixture): " + Unwrap(e));
                continue;
            }

            var setups = type.GetMethods().Where(m => m.GetCustomAttributes<SetUpAttribute>().Any()).ToList();
            var teardowns = type.GetMethods().Where(m => m.GetCustomAttributes<TearDownAttribute>().Any()).ToList();
            foreach (var m in methods.OrderBy(m => m.Name))
            {
                var cases = m.GetCustomAttributes<TestCaseAttribute>().Select(c => c.Arguments).ToList();
                if (cases.Count == 0)
                    cases.Add(null);
                foreach (var a in cases)
                {
                    var name = type.Name + "." + m.Name + (a == null ? "" : "(" + string.Join(",", a.Select(x => x?.ToString() ?? "null")) + ")");
                    if (filter != null && name.IndexOf(filter, StringComparison.OrdinalIgnoreCase) < 0)
                        continue;
                    var sw = Stopwatch.StartNew();
                    try
                    {
                        foreach (var s in setups) s.Invoke(fixture, null);
                        try
                        {
                            m.Invoke(fixture, a);
                        }
                        finally
                        {
                            foreach (var t in teardowns) t.Invoke(fixture, null);
                        }

                        pass++;
                        Console.WriteLine("  PASS " + name + " (" + sw.ElapsedMilliseconds + " ms)");
                    }
                    catch (Exception e)
                    {
                        var inner = e is TargetInvocationException && e.InnerException != null ? e.InnerException : e;
                        if (inner is SuccessException)
                        {
                            pass++;
                            Console.WriteLine("  PASS " + name);
                        }
                        else if (inner is IgnoreException || inner is InconclusiveException)
                        {
                            skip++;
                            Console.WriteLine("  SKIP " + name + ": " + inner.Message);
                        }
                        else
                        {
                            fail++;
                            failures.Add(name + ": " + Unwrap(e));
                            Console.WriteLine("  FAIL " + name);
                        }
                    }
                }
            }
        }

        Console.WriteLine();
        foreach (var f in failures)
            Console.WriteLine("FAILED " + f + "\n");
        Console.WriteLine($"Arena core tests: {pass} passed, {fail} failed, {skip} skipped");
        return fail == 0 ? 0 : 1;
    }

    private static string Unwrap(Exception e)
    {
        while (e is TargetInvocationException && e.InnerException != null)
            e = e.InnerException;
        return e.GetType().Name + ": " + e.Message + "\n" + e.StackTrace;
    }
}
