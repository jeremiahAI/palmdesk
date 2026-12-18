package me.saffer.sill.android

import me.saffer.sill.android.files.Base64URL
import me.saffer.sill.android.files.FileChunk
import me.saffer.sill.android.files.FileNames
import me.saffer.sill.android.files.FileOp
import me.saffer.sill.android.files.FilePolicy
import me.saffer.sill.android.files.FilePolicy.Offering
import me.saffer.sill.android.files.FileReason
import me.saffer.sill.android.files.FileTransfer
import me.saffer.sill.android.files.FilesCopy
import me.saffer.sill.android.protocol.Payloads
import me.saffer.sill.android.protocol.WindowList
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer

/** Files.swift's wire and FilePolicy.swift's pure rules, against files/Files.kt and files/FilePolicy.kt. */
class FilesWireTest {
    private fun json(t: FileTransfer) = String(t.payload!!, Charsets.UTF_8)
    private fun parse(s: String) = FileTransfer.parse(s.toByteArray(Charsets.UTF_8))

    // MARK: kind 49, as Swift's JSONEncoder writes it

    @Test fun offerAsSwiftWritesIt() {
        val t = FileTransfer.offer(7, listOf(FileTransfer.File(1, "a/b.txt", 3, "public.plain-text"), FileTransfer.File(4_000_000_000, "é", 0)))
        assertEquals("""{"op":"offer","transfer":7,"files":[{"id":1,"name":"a\/b.txt","size":3,"type":"public.plain-text"},{"id":4000000000,"name":"é","size":0}]}""", json(t))
        assertEquals(t, parse(json(t)))
    }

    @Test fun everyOpAsSwiftWritesIt() {
        assertEquals("""{"op":"answer","transfer":9,"accept":true}""", json(FileTransfer.accepted(9)))
        assertEquals("""{"op":"answer","transfer":9,"accept":false,"reason":"tooMany"}""", json(FileTransfer.refused(9, FileReason.TOO_MANY)))
        assertEquals("""{"op":"ack","transfer":9,"file":2,"offset":65536}""", json(FileTransfer.ack(9, 2, 65536)))
        assertEquals("""{"op":"end","transfer":9,"file":2,"sha256":"abc"}""", json(FileTransfer.end(9, 2, "abc")))
        assertEquals("""{"op":"done","transfer":9,"kept":["a.txt","b 2.txt"],"place":"Downloads › Palmdesk"}""",
            json(FileTransfer.done(9, listOf("a.txt", "b 2.txt"), "Downloads › Palmdesk")))
        assertEquals("""{"op":"cancel","transfer":9,"reason":"cancelled"}""", json(FileTransfer.cancel(9, FileReason.CANCELLED)))
        assertEquals("""{"op":"pick","transfer":9}""", json(FileTransfer.pick(9)))
        assertEquals("""{"op":"offer","transfer":1,"files":[{"id":1,"name":"x","size":1}],"drop":{"x":0.5,"y":1},"asked":true}""",
            json(FileTransfer.offer(1, listOf(FileTransfer.File(1, "x", 1)), FileTransfer.Point(0.5, 1.0), asked = true)))
        // Every reason's name exactly as FileReason's raw values.
        assertEquals(listOf("off", "notPaired", "locked", "busy", "tooMany", "tooBig", "noRoom", "rate", "declined", "noAnswer", "stalled",
            "damaged", "lost", "cantSave", "cantRead", "nothingChosen", "background", "cancelled"), FileReason.entries.map { it.wire })
    }

    @Test fun readsTheMacsMessages() {
        val t = parse("""{"accept":true,"transfer":4294967295,"op":"answer","future":[1]}""")!!
        assertEquals(FileOp.ANSWER, t.knownOp); assertEquals(4294967295L, t.transfer); assertEquals(true, t.accept)
        val o = parse("""{"op":"offer","transfer":3,"asked":true,"files":[{"id":5,"name":"Report.pdf","size":18446744073709551615,"type":"com.adobe.pdf"}]}""")!!
        assertEquals(Long.MAX_VALUE, o.files!![0].size)     // saturates: refused as too big, as UInt64 is
        assertEquals("""a/b""", parse("""{"op":"done","place":"a\/b"}""")!!.place)
        assertNull(parse("""{"op":"x","transfer":-1}"""))
        assertNull(parse("""{"op":"x","transfer":4294967296}"""))
        assertNull(parse("""{"op":"x","transfer":1.5}"""))
        assertNull(parse("""{"op":"x","files":[{"id":1,"name":"a"}]}"""))
        assertNull(parse("""{"op":"x","accept":"yes"}"""))
        assertNull(parse("""{"transfer":1}"""))
        assertNull(parse("""{"op":"x"} trailing"""))
        assertNull(FileTransfer.parse(ByteArray(FileTransfer.MAX_PAYLOAD + 1) { ' '.code.toByte() }))
        assertEquals(null, parse("""{"op":"newThing"}""")!!.knownOp)
        assertEquals(null, parse("""{"op":"cancel","reason":"newReason"}""")!!.knownReason)
    }

    // MARK: kind 34, as FileChunk packs it

    @Test fun chunkLayout() {
        val bytes = byteArrayOf(1, 2, 3)
        val d = FileChunk.pack(0xFEDCBA98, "", 1L shl 40, 65536, bytes)
        assertEquals(FileChunk.HEADER_BYTES + 3, d.size)
        val b = ByteBuffer.wrap(d)
        assertEquals(0xFEDCBA98.toInt(), b.getInt(0)); assertEquals(0, b.getShort(4).toInt())
        assertEquals(1L shl 40, b.getLong(6)); assertEquals(65536L, b.getLong(14))
        assertArrayEquals(bytes, d.copyOfRange(22, 25))
        val p = FileChunk.unpack(d)!!
        assertEquals(0xFEDCBA98L, p.id); assertEquals("", p.name); assertEquals(1L shl 40, p.total); assertEquals(65536L, p.offset)
        assertArrayEquals(bytes, p.bytes)
        // A name (#66's) is read and ignored.
        val named = FileChunk.unpack(FileChunk.pack(1, "né", 2, 0, byteArrayOf(9, 9)))!!
        assertEquals("né", named.name); assertArrayEquals(byteArrayOf(9, 9), named.bytes)
        assertNull(FileChunk.unpack(ByteArray(5)))
        assertNull(FileChunk.unpack(d.copyOf(21)))
    }

    @Test fun base64url() {
        val sha = java.security.MessageDigest.getInstance("SHA-256").digest("abc".toByteArray())
        val s = Base64URL.encode(sha)
        assertEquals("ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0", s)
        assertArrayEquals(sha, Base64URL.decode(s))
        assertNull(Base64URL.decode("$s="))
        assertNull(Base64URL.decode("a"))
        assertNull(Base64URL.decode("ab+/"))
    }

    // MARK: the hello and the window list

    @Test fun helloSaysFilesAndTheListIsRead() {
        assertEquals(1, JSONObject(Payloads.hello("0.6.2", "1", "phone", files = 1)).getInt("files"))
        assertFalse(JSONObject(Payloads.hello("0.6.2", "1", "phone")).has("files"))
        assertEquals(2, WindowList.parse("""{"macName":"M","windows":[],"active":{"desktop":{}},"files":2}""".toByteArray())?.files)
        assertNull(WindowList.parse("""{"macName":"M","windows":[],"active":{"desktop":{}}}""".toByteArray())?.files)
    }

    // MARK: FilePolicy

    @Test fun deviceOffers() {
        val P = FilePolicy
        assertEquals(Offering.HIDDEN, P.deviceOffers(false, 1, "1", false, true, false))
        assertEquals(Offering.HIDDEN, P.deviceOffers(true, 1, "1", true, true, false))
        assertEquals(Offering.HIDDEN, P.deviceOffers(true, null, null, false, true, false))
        assertEquals(Offering.OLDER, P.deviceOffers(true, null, "0.6.0", false, true, false))
        assertEquals(Offering.OFF, P.deviceOffers(true, 0, "1", false, true, false))
        assertEquals(Offering.NOT_PAIRED, P.deviceOffers(true, 1, "1", false, null, false))
        assertEquals(Offering.NOT_PAIRED, P.deviceOffers(true, 1, "1", false, false, false))
        assertEquals(Offering.BUSY, P.deviceOffers(true, 1, "1", false, true, true))
        assertEquals(Offering.YES, P.deviceOffers(true, 1, "1", false, true, false))
        assertEquals(Offering.HIDDEN, P.deviceGets(true, 1, false, true, false))
        assertEquals(Offering.YES, P.deviceGets(true, 2, false, true, false))
        assertEquals(Offering.BUSY, P.deviceGets(true, 2, false, true, true))
        assertEquals(Offering.NOT_PAIRED, P.deviceGets(true, 2, false, null, false))
        assertEquals(Offering.HIDDEN, P.deviceGets(true, 2, true, true, false))
    }

    @Test fun offersAndAnswers() {
        val P = FilePolicy
        val f = { id: Long, size: Long -> FileTransfer.File(id, "f$id", size) }
        assertNull(P.offer(FileTransfer.offer(1, emptyList())))
        assertNull(P.offer(FileTransfer.offer(1, listOf(f(1, 1), f(1, 2)))))
        assertNull(P.offer(FileTransfer(op = "offer", files = listOf(f(1, 1)))))
        assertEquals(Long.MAX_VALUE, P.offer(FileTransfer.offer(1, listOf(f(1, Long.MAX_VALUE), f(2, 5))))!!.total)
        assertNull(P.offer(FileTransfer.offer(1, listOf(f(1, 1)), FileTransfer.Point(Double.NaN, 0.0)))!!.drop)
        val one = P.offer(FileTransfer.offer(1, listOf(f(1, 10))))!!
        assertEquals(FilePolicy.DeviceAnswer.Refuse(FileReason.BUSY), P.deviceAnswers(one, true, true, false))
        assertEquals(FilePolicy.DeviceAnswer.Ask, P.deviceAnswers(one, false, true, false))
        assertEquals(FilePolicy.DeviceAnswer.Accept, P.deviceAnswers(one, false, false, false))
        assertEquals(FilePolicy.DeviceAnswer.Accept, P.deviceAnswers(one, false, true, true))
        val many = P.offer(FileTransfer.offer(1, (1L..501L).map { f(it, 1) }))!!
        assertEquals(FilePolicy.DeviceAnswer.Refuse(FileReason.TOO_MANY), P.deviceAnswers(many, false, false, true))
        val big = P.offer(FileTransfer.offer(1, listOf(f(1, FilePolicy.MAX_BYTES + 1))))!!
        assertEquals(FilePolicy.DeviceAnswer.Refuse(FileReason.TOO_BIG), P.deviceAnswers(big, false, false, false))
        val asked = P.offer(FileTransfer.offer(5, listOf(f(1, 1)), asked = true))!!
        assertTrue(P.askedFor(asked, 5, 100.0, 100.0 + 210))
        assertFalse(P.askedFor(asked, 5, 100.0, 100.0 + 211))
        assertFalse(P.askedFor(asked, 6, 100.0, 101.0))
        assertFalse(P.askedFor(one, 1, 100.0, 101.0))
    }

    // MARK: FileNames

    @Test fun namesAreCleaned() {
        val C = FileNames::clean
        assertEquals("a-b-c", C("a/b:c"))
        assertEquals("a-b", C("a\u0000b"))
        assertEquals("ab", C("a‮b​"))
        assertEquals("ab", C("a\nb "))
        assertEquals("File.profile", C(".profile"))
        assertEquals("File", C("  ...  "))
        assertEquals("File", C(""))
        assertEquals("name", C("  name . . "))
        assertEquals("é", C("é"))                     // NFC
        val long = "x".repeat(300) + ".jpeg"
        assertEquals("x".repeat(195) + ".jpeg", C(long))
        assertEquals(200, C(long).toByteArray().size)
        assertEquals(C(long), C(C(long)))                    // idempotent
        val emoji = "😀".repeat(60) + ".txt"
        assertTrue(C(emoji).toByteArray().size <= 200); assertTrue(C(emoji).endsWith("😀.txt"))
        assertEquals("y".repeat(200), C("y".repeat(250)))
        assertEquals("a.b", C("a.b"))
        // An extension longer than 16 bytes is not one: the name is cut as a whole.
        assertEquals(200, C("z".repeat(190) + "." + "e".repeat(20)).toByteArray().size)
    }

    @Test fun uniqueNames() {
        val taken = setOf("a.pdf", "a 2.pdf", "Notes")
        assertEquals("b.pdf", FileNames.unique("b.pdf") { it in taken })
        assertEquals("a 3.pdf", FileNames.unique("a.pdf") { it in taken })
        assertEquals("Notes 2", FileNames.unique("Notes") { it in taken })
        assertNull(FileNames.unique("q") { true })
    }

    @Test fun sizes() {
        assertEquals("1 byte", FilesCopy.size(1)); assertEquals("999 bytes", FilesCopy.size(999))
        assertEquals("1 KB", FilesCopy.size(1000)); assertEquals("1.5 GB", FilesCopy.size(1_500_000_000)); assertEquals("12.3 MB", FilesCopy.size(12_345_678))
        assertEquals("512 KB", FilesCopy.size(512_000)); assertEquals("100 GB", FilesCopy.size(100_000_000_000))
        assertEquals("Mac doesn’t take files now.", FilesCopy.reasonLine("off", "Mac", "phone"))
        assertEquals("Own words", FilesCopy.reasonLine("brandNew", "Mac", "phone", message = "Own words"))
        assertEquals("Mac couldn’t take the files.", FilesCopy.reasonLine("brandNew", "Mac", "phone"))
    }
}
